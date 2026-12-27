use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use anyhow::{Result, anyhow};
use fs::{FakeFs, Fs as _};
use futures::{FutureExt as _, channel::oneshot};
use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, point};
use project::Project;
use serde_json::json;
use settings::SettingsStore;
use util::path;
use workspace::dock::{DockPosition, Panel as _};

use crate::{
    GithubIssuesPanel, IssueFetcher, LoadState, Refresh,
    issues::{Issue, IssueFilter, IssueLabel, IssueQuery, IssueState},
};

type Response = Result<Vec<Issue>>;

/// Records every query and lets the test decide when and how each one is answered.
#[derive(Clone, Default)]
struct FakeGithub {
    requests: Arc<Mutex<Vec<(IssueQuery, Option<oneshot::Sender<Response>>)>>>,
}

impl FakeGithub {
    fn fetcher(&self) -> IssueFetcher {
        let requests = self.requests.clone();
        Arc::new(move |query| {
            let (sender, receiver) = oneshot::channel();
            requests.lock().unwrap().push((query, Some(sender)));
            async move { receiver.await? }.boxed()
        })
    }

    fn queries(&self) -> Vec<IssueQuery> {
        let requests = self.requests.lock().unwrap();
        requests.iter().map(|(query, _)| query.clone()).collect()
    }

    /// Returns false when the panel no longer waits for this request.
    fn respond(&self, index: usize, response: Response, cx: &mut VisualTestContext) -> bool {
        let sender = self.requests.lock().unwrap()[index].1.take().unwrap();
        let delivered = sender.send(response).is_ok();
        cx.run_until_parked();
        delivered
    }
}

fn issue(number: u64) -> Issue {
    Issue {
        number,
        title: format!("Issue {number}"),
        url: format!("https://github.com/frappe/erpnext/issues/{number}"),
        labels: vec![IssueLabel { name: "bug".into() }],
    }
}

fn init_test(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let settings = SettingsStore::test(cx);
        cx.set_global(settings);
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
        crate::init(cx);
    });
}

async fn panel_for_files(
    files: serde_json::Value,
    cx: &mut TestAppContext,
) -> (
    Entity<GithubIssuesPanel>,
    FakeGithub,
    Arc<FakeFs>,
    &mut VisualTestContext,
) {
    init_test(cx);
    let fs = FakeFs::new(cx.executor());
    fs.insert_tree(path!("/project"), files).await;
    let project = Project::test(fs.clone(), [Path::new(path!("/project"))], cx).await;
    let github = FakeGithub::default();
    let fetcher = github.fetcher();
    let (panel, cx) =
        cx.add_window_view(|window, cx| GithubIssuesPanel::new(project, fetcher, window, cx));
    (panel, github, fs, cx)
}

fn activate(panel: &Entity<GithubIssuesPanel>, cx: &mut VisualTestContext) {
    panel.update_in(cx, |panel, window, cx| panel.set_active(true, window, cx));
    cx.run_until_parked();
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn remove_worktree(panel: &Entity<GithubIssuesPanel>, cx: &mut VisualTestContext) {
    let project = panel.read_with(cx, |panel, _| panel.project.clone());
    project.update(cx, |project, cx| {
        let id = project.visible_worktrees(cx).next().unwrap().read(cx).id();
        project.remove_worktree(id, cx);
    });
    cx.run_until_parked();
}

async fn add_worktree(panel: &Entity<GithubIssuesPanel>, path: &str, cx: &mut VisualTestContext) {
    let project = panel.read_with(cx, |panel, _| panel.project.clone());
    project
        .update(cx, |project, cx| {
            project.find_or_create_worktree(path, true, cx)
        })
        .await
        .unwrap();
    cx.run_until_parked();
}

fn failure(panel: &Entity<GithubIssuesPanel>, cx: &mut VisualTestContext) -> String {
    panel.read_with(cx, |panel, _| match &panel.state {
        LoadState::Failed(message) => message.clone(),
        _ => panic!("expected the panel to show an error"),
    })
}

#[gpui::test]
async fn loads_only_once_shown_and_lists_issues(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    cx.run_until_parked();
    assert!(github.queries().is_empty());

    activate(&panel, cx);
    assert!(cx.debug_bounds("github-issues-loading").is_some());
    let queries = github.queries();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].root, Path::new(path!("/project")));
    assert_eq!(queries[0].repo, None);
    assert_eq!(queries[0].filter, IssueFilter::default());

    assert!(github.respond(0, Ok(vec![issue(1), issue(2)]), cx));
    assert!(cx.debug_bounds("github-issues-loading").is_none());
    assert!(cx.debug_bounds("github-issue-1").is_some());
    assert!(cx.debug_bounds("github-issue-2").is_some());
}

#[gpui::test]
async fn clicking_an_issue_opens_its_url(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);
    github.respond(0, Ok(vec![issue(1), issue(2)]), cx);

    click("github-issue-2", cx);
    assert_eq!(cx.opened_url(), Some(issue(2).url));
}

#[gpui::test]
async fn shows_an_empty_state(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);
    github.respond(0, Ok(Vec::new()), cx);
    assert!(cx.debug_bounds("github-issues-empty").is_some());
}

#[gpui::test]
async fn shows_an_error_and_recovers_on_refresh(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);
    github.respond(0, Err(anyhow!("gh failed: not logged in")), cx);
    assert!(cx.debug_bounds("github-issues-error").is_some());
    assert_eq!(failure(&panel, cx), "gh failed: not logged in");

    click("github-issues-refresh", cx);
    assert!(cx.debug_bounds("github-issues-loading").is_some());
    github.respond(1, Ok(vec![issue(3)]), cx);
    assert!(cx.debug_bounds("github-issues-error").is_none());
    assert!(cx.debug_bounds("github-issue-3").is_some());
}

#[gpui::test]
async fn refresh_action_reloads(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);
    github.respond(0, Ok(vec![issue(1)]), cx);

    panel.update_in(cx, |panel, window, cx| {
        panel.focus_handle(cx).focus(window, cx)
    });
    cx.dispatch_action(Refresh);
    cx.run_until_parked();
    assert_eq!(github.queries().len(), 2);
}

#[gpui::test]
async fn filter_controls_refetch_and_drop_the_stale_request(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);

    let states = cx.debug_bounds("github-issues-state").unwrap();
    let closed_button = states.center();
    cx.simulate_click(closed_button, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(github.queries()[1].filter.state, IssueState::Closed);

    assert!(!github.respond(0, Ok(vec![issue(1)]), cx));
    assert!(cx.debug_bounds("github-issues-loading").is_some());
    assert!(cx.debug_bounds("github-issue-1").is_none());

    let all_button = point(
        states.origin.x + states.size.width * (5. / 6.),
        states.center().y,
    );
    cx.simulate_click(all_button, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(github.queries()[2].filter.state, IssueState::All);

    cx.simulate_click(all_button, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        github.queries().len(),
        3,
        "an unchanged filter must not refetch"
    );

    click("github-issues-assigned-to-me", cx);
    assert!(github.queries()[3].filter.assigned_to_me);

    click("github-issues-label", cx);
    cx.simulate_input("good first issue");
    cx.run_until_parked();
    assert_eq!(github.queries().len(), 4, "typing must not refetch");
    cx.dispatch_action(menu::Confirm);
    cx.run_until_parked();
    assert_eq!(
        github.queries()[4].filter,
        IssueFilter {
            state: IssueState::All,
            assigned_to_me: true,
            label: Some("good first issue".into()),
        }
    );
}

#[gpui::test]
async fn project_file_overrides_the_repo_and_is_reread(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(
        json!({".frappe-ide.json": r#"{"repo": "frappe/erpnext"}"#}),
        cx,
    )
    .await;
    activate(&panel, cx);
    let repo_of = |index: usize| {
        let repo = github.queries()[index].repo.clone();
        repo.map(|repo| repo.as_str().to_string())
    };
    assert_eq!(repo_of(0).as_deref(), Some("frappe/erpnext"));
    github.respond(0, Ok(vec![issue(1)]), cx);
    assert!(cx.debug_bounds("github-issues-repo").is_some());

    fs.insert_file(
        path!("/project/.frappe-ide.json"),
        br#"{"repo": "frappe/hrms"}"#.to_vec(),
    )
    .await;
    click("github-issues-refresh", cx);
    assert_eq!(repo_of(1).as_deref(), Some("frappe/hrms"));
}

#[gpui::test]
async fn invalid_project_file_is_an_error_and_never_reaches_gh(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(
        json!({".frappe-ide.json": r#"{"repo": "evil.example/owner/name"}"#}),
        cx,
    )
    .await;
    activate(&panel, cx);
    assert!(failure(&panel, cx).contains(".frappe-ide.json"));

    let oversized = format!(r#"{{"repo": "a/b", "x": "{}"}}"#, "x".repeat(70_000));
    fs.insert_file(path!("/project/.frappe-ide.json"), oversized.into_bytes())
        .await;
    click("github-issues-refresh", cx);
    assert!(failure(&panel, cx).contains("too large"));
    assert!(github.queries().is_empty());
}

#[gpui::test]
async fn project_file_must_not_be_a_symlink(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(json!({}), cx).await;
    fs.insert_tree(
        path!("/outside"),
        json!({"config.json": r#"{"repo": "a/b"}"#}),
    )
    .await;
    fs.create_symlink(
        path!("/project/.frappe-ide.json").as_ref(),
        path!("/outside/config.json").into(),
    )
    .await
    .unwrap();
    activate(&panel, cx);
    assert!(failure(&panel, cx).contains("regular file"));
    assert!(github.queries().is_empty());
}

#[gpui::test]
async fn dock_position_is_saved_in_user_settings(cx: &mut TestAppContext) {
    let (panel, _, fs, cx) = panel_for_files(json!({}), cx).await;
    fs.create_dir(paths::settings_file().parent().unwrap())
        .await
        .unwrap();
    panel.update_in(cx, |panel, window, cx| {
        assert_eq!(panel.position(window, cx), DockPosition::Right);
        panel.set_position(DockPosition::Left, window, cx);
    });
    cx.run_until_parked();

    panel.update_in(cx, |panel, window, cx| {
        assert_eq!(panel.position(window, cx), DockPosition::Left);
    });
    let saved = fs.load(paths::settings_file()).await.unwrap();
    assert!(saved.contains("github_issues_panel"), "{saved}");
    assert!(saved.contains("\"left\""), "{saved}");
}

#[gpui::test]
async fn refresh_without_a_folder_drops_the_running_fetch(cx: &mut TestAppContext) {
    let (panel, github, _, cx) = panel_for_files(json!({}), cx).await;
    activate(&panel, cx);
    remove_worktree(&panel, cx);
    panel.update(cx, |panel, cx| panel.refresh(cx));

    assert!(!github.respond(0, Ok(vec![issue(1)]), cx));
    assert!(failure(&panel, cx).contains("Open a local folder"));
    assert!(cx.debug_bounds("github-issue-1").is_none());
}

#[gpui::test]
async fn visible_panel_follows_the_project_root(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(
        json!({".frappe-ide.json": r#"{"repo": "frappe/erpnext"}"#}),
        cx,
    )
    .await;
    fs.insert_tree(path!("/second"), json!({})).await;
    activate(&panel, cx);
    github.respond(0, Ok(vec![issue(1)]), cx);

    add_worktree(&panel, path!("/second"), cx).await;
    assert_eq!(
        github.queries().len(),
        1,
        "the root is still the first folder"
    );

    remove_worktree(&panel, cx);
    assert_eq!(github.queries().len(), 2);
    assert_eq!(github.queries()[1].root, Path::new(path!("/second")));
    assert!(cx.debug_bounds("github-issues-repo").is_none());

    remove_worktree(&panel, cx);
    assert!(!github.respond(1, Ok(vec![issue(2)]), cx));
    assert!(failure(&panel, cx).contains("Open a local folder"));

    add_worktree(&panel, path!("/project"), cx).await;
    assert_eq!(github.queries().len(), 3);
}

#[gpui::test]
async fn hidden_panel_forgets_the_old_root_and_loads_when_shown(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(json!({}), cx).await;
    fs.insert_tree(path!("/second"), json!({})).await;
    activate(&panel, cx);
    github.respond(0, Ok(vec![issue(1)]), cx);
    panel.update_in(cx, |panel, window, cx| panel.set_active(false, window, cx));

    remove_worktree(&panel, cx);
    add_worktree(&panel, path!("/second"), cx).await;
    assert!(cx.debug_bounds("github-issue-1").is_none());
    assert_eq!(github.queries().len(), 1);

    activate(&panel, cx);
    assert_eq!(github.queries()[1].root, Path::new(path!("/second")));
}

#[gpui::test]
async fn override_repo_stays_visible_while_loading_and_after_an_error(cx: &mut TestAppContext) {
    let (panel, github, fs, cx) = panel_for_files(
        json!({".frappe-ide.json": r#"{"repo": "frappe/erpnext"}"#}),
        cx,
    )
    .await;
    activate(&panel, cx);
    assert!(cx.debug_bounds("github-issues-loading").is_some());
    assert!(cx.debug_bounds("github-issues-repo").is_some());
    github.respond(0, Err(anyhow!("gh failed: not found")), cx);
    assert!(cx.debug_bounds("github-issues-error").is_some());
    assert!(cx.debug_bounds("github-issues-repo").is_some());

    fs.insert_file(path!("/project/.frappe-ide.json"), b"{".to_vec())
        .await;
    click("github-issues-refresh", cx);
    assert!(cx.debug_bounds("github-issues-error").is_some());
    assert!(
        cx.debug_bounds("github-issues-repo").is_none(),
        "an unreadable override names no repo"
    );
}

#[test]
fn missing_project_root_is_not_reported_as_missing_gh() {
    let query = IssueQuery {
        root: std::env::temp_dir().join("github-issues-panel-test-no-such-folder"),
        repo: None,
        filter: IssueFilter::default(),
    };
    let error = futures::executor::block_on(crate::fetch_with_gh(query)).unwrap_err();
    assert!(
        format!("{error:#}").contains("no longer exists"),
        "{error:#}"
    );
}
