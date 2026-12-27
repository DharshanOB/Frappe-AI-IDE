//! A dock panel that shows the current repository's GitHub issues as a task list.
//!
//! Issues are fetched with the `gh` CLI (`gh issue list --json ...`), so the user's existing
//! `gh auth login` is reused and no tokens are handled here.

#[cfg(test)]
mod github_issues_panel_tests;
mod issues;

use std::{io::ErrorKind, path::Path, path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result, bail, ensure};
use fs::Fs;
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{
    Action, App, AsyncWindowContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Pixels, Render, Styled, Task, WeakEntity, Window, actions, px,
};
use project::Project;
use settings::{DockSide, RegisterSetting, Settings};
use ui::{
    Checkbox, IconButton, IconName, Label, LabelSize, ListItem, ToggleButtonGroup,
    ToggleButtonGroupStyle, ToggleButtonSimple, Tooltip, prelude::*,
};
use ui_input::InputField;
use workspace::{
    Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};

use issues::{
    Issue, IssueFilter, IssueQuery, IssueState, MAX_PROJECT_FILE_BYTES, PROJECT_FILE, RepoName,
    gh_arguments, label_from_text, parse_issues, parse_repo_override,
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

#[derive(Debug, Clone, Copy, PartialEq, RegisterSetting)]
struct GithubIssuesPanelSettings {
    dock: DockSide,
}

impl Settings for GithubIssuesPanelSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        // Dev builds read default.json at runtime from the checkout that contains the binary. With a
        // target directory shared between worktrees that file can be older than this setting, so
        // the default is repeated here instead of panicking at startup.
        Self {
            dock: content
                .github_issues_panel
                .as_ref()
                .and_then(|panel| panel.dock)
                .unwrap_or(DockSide::Right),
        }
    }
}

type IssueFetcher = Arc<dyn Fn(IssueQuery) -> BoxFuture<'static, Result<Vec<Issue>>> + Send + Sync>;

enum LoadState {
    Idle,
    Loading,
    Loaded {
        repo: Option<RepoName>,
        issues: Vec<Issue>,
    },
    Failed(String),
}

pub struct GithubIssuesPanel {
    project: Entity<Project>,
    fs: Arc<dyn Fs>,
    fetcher: IssueFetcher,
    focus_handle: FocusHandle,
    filter: IssueFilter,
    label_input: Entity<InputField>,
    state: LoadState,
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
        workspace.update_in(&mut cx, |workspace, window, cx| {
            let project = workspace.project().clone();
            let fetcher: IssueFetcher = Arc::new(|query| fetch_with_gh(query).boxed());
            cx.new(|cx| Self::new(project, fetcher, window, cx))
        })
    }

    fn new(
        project: Entity<Project>,
        fetcher: IssueFetcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            fs: project.read(cx).fs().clone(),
            project,
            fetcher,
            focus_handle: cx.focus_handle(),
            filter: IssueFilter::default(),
            label_input: cx
                .new(|cx| InputField::new(window, cx, "Filter by label, then press Enter")),
            state: LoadState::Idle,
            fetch_task: Task::ready(()),
        }
    }

    fn project_root(&self, cx: &App) -> Option<PathBuf> {
        let worktree = self
            .project
            .read(cx)
            .visible_worktrees(cx)
            .find(|worktree| worktree.read(cx).is_local())?;
        Some(worktree.read(cx).abs_path().to_path_buf())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project_root(cx) else {
            self.state = LoadState::Failed("Open a local folder to see its issues.".into());
            cx.notify();
            return;
        };
        self.state = LoadState::Loading;
        cx.notify();
        let fs = self.fs.clone();
        let fetcher = self.fetcher.clone();
        let filter = self.filter.clone();
        let fetch = cx.background_spawn(async move {
            let repo = load_repo_override(fs.as_ref(), &root).await?;
            let query = IssueQuery {
                root,
                repo: repo.clone(),
                filter,
            };
            let issues = fetcher(query).await?;
            anyhow::Ok((repo, issues))
        });
        // Replacing the task cancels a fetch that is still running, so a slow answer to an older
        // filter can never overwrite a newer one.
        self.fetch_task = cx.spawn(async move |this, cx| {
            let result = fetch.await;
            this.update(cx, |this, cx| {
                this.state = match result {
                    Ok((repo, issues)) => LoadState::Loaded { repo, issues },
                    Err(error) => LoadState::Failed(format!("{error:#}")),
                };
                cx.notify();
            })
            .ok();
        });
    }

    fn update_filter(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut IssueFilter)) {
        let previous = self.filter.clone();
        change(&mut self.filter);
        if self.filter != previous {
            self.refresh(cx);
        }
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state_buttons = IssueState::ALL.map(|state| {
            ToggleButtonSimple::new(
                state.title(),
                cx.listener(move |this, _, _, cx| {
                    this.update_filter(cx, |filter| filter.state = state)
                }),
            )
        });
        let selected_state = IssueState::ALL
            .iter()
            .position(|state| *state == self.filter.state)
            .unwrap_or_default();

        v_flex()
            .px_2()
            .pb_2()
            .gap_2()
            .child(
                div().debug_selector(|| "github-issues-state".into()).child(
                    ToggleButtonGroup::single_row("github-issues-state", state_buttons)
                        .style(ToggleButtonGroupStyle::Outlined)
                        .selected_index(selected_state),
                ),
            )
            .child(
                div()
                    .debug_selector(|| "github-issues-label".into())
                    .on_action(cx.listener(|this, _: &menu::Confirm, _, cx| {
                        let label = label_from_text(&this.label_input.read(cx).text(cx));
                        this.update_filter(cx, |filter| filter.label = label);
                    }))
                    .child(self.label_input.clone()),
            )
            .child(
                h_flex().child(
                    div()
                        .debug_selector(|| "github-issues-assigned-to-me".into())
                        .child(
                            Checkbox::new(
                                "github-issues-assigned-to-me",
                                self.filter.assigned_to_me.into(),
                            )
                            .label("Assigned to me")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_filter(cx, |filter| {
                                    filter.assigned_to_me = !filter.assigned_to_me
                                })
                            })),
                        ),
                ),
            )
    }
}

async fn load_repo_override(fs: &dyn Fs, root: &Path) -> Result<Option<RepoName>> {
    let path = root.join(PROJECT_FILE);
    let load = async {
        let Some(metadata) = fs.metadata(&path).await? else {
            return Ok(None);
        };
        // The opened repository controls this file: do not follow a link out of the project, block
        // on a pipe or read an endless file.
        ensure!(
            !metadata.is_symlink && !metadata.is_dir && !metadata.is_fifo,
            "it must be a regular file"
        );
        ensure!(metadata.len <= MAX_PROJECT_FILE_BYTES, "it is too large");
        parse_repo_override(&fs.load_bytes(&path).await?)
    };
    load.await
        .with_context(|| format!("reading {PROJECT_FILE}"))
}

/// Runs `gh issue list` in the project root. Zed started from the Dock has a minimal PATH, so
/// Homebrew locations are tried as a fallback.
async fn fetch_with_gh(query: IssueQuery) -> Result<Vec<Issue>> {
    let arguments = gh_arguments(query.repo.as_ref(), &query.filter);
    for program in ["gh", "/opt/homebrew/bin/gh", "/usr/local/bin/gh"] {
        let output = util::command::new_command(program)
            .args(&arguments)
            .current_dir(&query.root)
            .kill_on_drop(true)
            .output()
            .await;
        match output {
            Ok(output) if output.status.success() => return parse_issues(&output.stdout),
            Ok(output) => {
                bail!(
                    "gh failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| format!("running `{program}`")),
        }
    }
    bail!("`gh` was not found. Install the GitHub CLI and run `gh auth login`.")
}

impl EventEmitter<PanelEvent> for GithubIssuesPanel {}

impl Focusable for GithubIssuesPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GithubIssuesPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let repo = match &self.state {
            LoadState::Loaded { repo, .. } => repo.as_ref(),
            _ => None,
        };
        let header = h_flex()
            .justify_between()
            .px_2()
            .py_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(Label::new("GitHub Issues"))
                    .when_some(repo, |this, repo| {
                        this.child(
                            div().debug_selector(|| "github-issues-repo".into()).child(
                                Label::new(repo.as_str().to_string())
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .debug_selector(|| "github-issues-refresh".into())
                    .child(
                        IconButton::new("refresh-issues", IconName::RotateCw)
                            .tooltip(Tooltip::text("Refresh"))
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            );

        let message = |selector: &'static str, text: SharedString, color: Color| {
            v_flex()
                .debug_selector(move || selector.into())
                .p_2()
                .child(Label::new(text).color(color))
        };
        let body = match &self.state {
            LoadState::Idle | LoadState::Loading => message(
                "github-issues-loading",
                "Loading issues…".into(),
                Color::Muted,
            ),
            LoadState::Failed(error) => {
                message("github-issues-error", error.clone().into(), Color::Error)
            }
            LoadState::Loaded { issues, .. } if issues.is_empty() => message(
                "github-issues-empty",
                "No issues match the filters.".into(),
                Color::Muted,
            ),
            LoadState::Loaded { issues, .. } => {
                v_flex().children(issues.iter().enumerate().map(|(ix, issue)| {
                    let number = issue.number;
                    let url = issue.url.clone();
                    let labels = issue
                        .labels
                        .iter()
                        .map(|label| label.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    div()
                        .debug_selector(move || format!("github-issue-{number}"))
                        .child(
                            ListItem::new(("github-issue", ix))
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                                .child(
                                    v_flex()
                                        .child(Label::new(format!("#{number} {}", issue.title)))
                                        .when(!labels.is_empty(), |this| {
                                            this.child(
                                                Label::new(labels)
                                                    .size(LabelSize::Small)
                                                    .color(Color::Muted),
                                            )
                                        }),
                                ),
                        )
                }))
            }
        };

        v_flex()
            .id("github-issues-panel")
            .key_context("GithubIssuesPanel")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .size_full()
            .child(header)
            .child(self.render_filters(cx))
            .child(
                div()
                    .id("github-issues-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}

impl Panel for GithubIssuesPanel {
    fn persistent_name() -> &'static str {
        "GitHub Issues"
    }

    fn panel_key() -> &'static str {
        PANEL_KEY
    }

    fn position(&self, _window: &Window, cx: &App) -> DockPosition {
        match GithubIssuesPanelSettings::get_global(cx).dock {
            DockSide::Left => DockPosition::Left,
            DockSide::Right => DockPosition::Right,
        }
    }

    fn position_is_valid(&self, position: DockPosition) -> bool {
        matches!(position, DockPosition::Left | DockPosition::Right)
    }

    fn set_position(&mut self, position: DockPosition, _: &mut Window, cx: &mut Context<Self>) {
        settings::update_settings_file(self.fs.clone(), cx, move |settings, _| {
            let dock = match position {
                DockPosition::Left | DockPosition::Bottom => DockSide::Left,
                DockPosition::Right => DockSide::Right,
            };
            settings.github_issues_panel.get_or_insert_default().dock = Some(dock);
        });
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
