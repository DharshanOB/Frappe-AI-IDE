//! A dock panel that shows the current repository's GitHub issues as a task list.
//!
//! Issues are fetched with the `gh` CLI (`gh issue list --json ...`), so the user's existing
//! `gh auth login` is reused and no tokens are handled here.

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow};
use gpui::{
    Action, App, AsyncWindowContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Pixels, Render, Styled, Task, WeakEntity, Window, actions, px,
};
use project::Project;
use serde::Deserialize;
use ui::{IconButton, IconName, Label, LabelSize, ListItem, Tooltip, prelude::*};
use workspace::{
    Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};

actions!(
    github_issues_panel,
    [
        /// Toggles focus on the GitHub issues panel.
        ToggleFocus,
        /// Reloads the issue list from GitHub.
        Refresh,
    ]
);

const PANEL_KEY: &str = "GithubIssuesPanel";

#[derive(Clone, Debug, Deserialize)]
struct IssueLabel {
    name: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Issue {
    number: u64,
    title: String,
    url: String,
    #[serde(default)]
    labels: Vec<IssueLabel>,
}

enum LoadState {
    Idle,
    Loading,
    Loaded(Vec<Issue>),
    Failed(String),
}

pub struct GithubIssuesPanel {
    project: Entity<Project>,
    focus_handle: FocusHandle,
    state: LoadState,
    position: DockPosition,
    fetch_task: Task<()>,
}

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &ToggleFocus, window, cx| {
            workspace.toggle_panel_focus::<GithubIssuesPanel>(window, cx);
        });
    })
    .detach();
}

impl GithubIssuesPanel {
    pub async fn load(
        workspace: WeakEntity<Workspace>,
        mut cx: AsyncWindowContext,
    ) -> Result<Entity<Self>> {
        workspace.update_in(&mut cx, |workspace, _window, cx| {
            let project = workspace.project().clone();
            cx.new(|cx| Self::new(project, cx))
        })
    }

    fn new(project: Entity<Project>, cx: &mut Context<Self>) -> Self {
        Self {
            project,
            focus_handle: cx.focus_handle(),
            state: LoadState::Idle,
            position: DockPosition::Right,
            fetch_task: Task::ready(()),
        }
    }

    fn project_root(&self, cx: &App) -> Option<PathBuf> {
        let worktree = self.project.read(cx).visible_worktrees(cx).next()?;
        Some(worktree.read(cx).abs_path().to_path_buf())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project_root(cx) else {
            self.state = LoadState::Failed("Open a folder to see its issues.".into());
            cx.notify();
            return;
        };
        self.state = LoadState::Loading;
        cx.notify();
        let task = cx.background_spawn(async move { fetch_issues(root) });
        self.fetch_task = cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.state = match result {
                    Ok(issues) => LoadState::Loaded(issues),
                    Err(error) => LoadState::Failed(format!("{error:#}")),
                };
                cx.notify();
            })
            .ok();
        });
    }
}

/// Runs `gh issue list` in `root`. Zed started from the Dock has a minimal PATH, so Homebrew
/// locations are tried as a fallback.
fn fetch_issues(root: PathBuf) -> Result<Vec<Issue>> {
    let candidates = ["gh", "/opt/homebrew/bin/gh", "/usr/local/bin/gh"];
    let mut last_error = anyhow!("`gh` was not found. Install the GitHub CLI and run `gh auth login`.");
    for program in candidates {
        let output = util::new_std_command(program)
            .args([
                "issue", "list", "--state", "open", "--limit", "50", "--json",
                "number,title,url,labels",
            ])
            .current_dir(&root)
            .output();
        match output {
            Ok(output) if output.status.success() => {
                return serde_json::from_slice(&output.stdout).context("parsing `gh` output");
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                return Err(anyhow!("gh failed: {stderr}"));
            }
            Err(error) => last_error = anyhow!(error).context(format!("running `{program}`")),
        }
    }
    Err(last_error)
}

impl EventEmitter<PanelEvent> for GithubIssuesPanel {}

impl Focusable for GithubIssuesPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GithubIssuesPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = h_flex()
            .justify_between()
            .px_2()
            .py_1()
            .child(Label::new("GitHub Issues").size(LabelSize::Default))
            .child(
                IconButton::new("refresh-issues", IconName::RotateCw)
                    .tooltip(Tooltip::text("Refresh"))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );

        let body = match &self.state {
            LoadState::Idle | LoadState::Loading => {
                v_flex().p_2().child(Label::new("Loading issues…").color(Color::Muted))
            }
            LoadState::Failed(message) => {
                v_flex().p_2().child(Label::new(message.clone()).color(Color::Error))
            }
            LoadState::Loaded(issues) if issues.is_empty() => {
                v_flex().p_2().child(Label::new("No open issues.").color(Color::Muted))
            }
            LoadState::Loaded(issues) => {
                v_flex().children(issues.iter().enumerate().map(|(ix, issue)| {
                    let url = issue.url.clone();
                    let labels = issue
                        .labels
                        .iter()
                        .map(|label| label.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    ListItem::new(("github-issue", ix))
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                        .child(
                            v_flex()
                                .child(Label::new(format!("#{} {}", issue.number, issue.title)))
                                .when(!labels.is_empty(), |this| {
                                    this.child(
                                        Label::new(labels).size(LabelSize::Small).color(Color::Muted),
                                    )
                                }),
                        )
                }))
            }
        };

        v_flex()
            .id("github-issues-panel")
            .key_context("GithubIssuesPanel")
            .track_focus(&self.focus_handle)
            .size_full()
            .child(header)
            .child(body)
    }
}

impl Panel for GithubIssuesPanel {
    fn persistent_name() -> &'static str {
        "GitHub Issues"
    }

    fn panel_key() -> &'static str {
        PANEL_KEY
    }

    fn position(&self, _window: &Window, _cx: &App) -> DockPosition {
        self.position
    }

    fn position_is_valid(&self, position: DockPosition) -> bool {
        matches!(position, DockPosition::Left | DockPosition::Right)
    }

    fn set_position(&mut self, position: DockPosition, _: &mut Window, cx: &mut Context<Self>) {
        self.position = position;
        cx.notify();
    }

    fn default_size(&self, _window: &Window, _cx: &App) -> Pixels {
        px(320.)
    }

    fn icon(&self, _window: &Window, _cx: &App) -> Option<IconName> {
        Some(IconName::ListTodo)
    }

    fn icon_tooltip(&self, _window: &Window, _cx: &App) -> Option<&'static str> {
        Some("GitHub Issues")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleFocus)
    }

    fn set_active(&mut self, active: bool, _window: &mut Window, cx: &mut Context<Self>) {
        // Load lazily the first time the panel is shown (and retry after a failure), so nothing
        // runs while the workspace is still starting up.
        if active && matches!(self.state, LoadState::Idle | LoadState::Failed(_)) {
            self.refresh(cx);
        }
    }

    fn activation_priority(&self) -> u32 {
        8
    }
}
