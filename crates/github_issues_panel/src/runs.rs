//! Pure data for agent runs: how to start the runner and how to read the records it leaves.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use crate::issues::{IssueSource, RepoName};

pub(crate) const RUNNER_VARIABLE: &str = "FRAPPE_RUNNER";
pub(crate) const MAX_RECORD_BYTES: u64 = 1024 * 1024;

/// The runner comes from the user's own settings or environment. A relative path is refused,
/// because it could end up naming a file of the opened repository.
pub(crate) fn runner_path(setting: Option<&str>, environment: Option<OsString>) -> Result<PathBuf> {
    let path = setting
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            environment
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })
        .with_context(|| {
            format!(
                "Set `github_issues_panel.runner` in your user settings, or {RUNNER_VARIABLE}, \
                 to the absolute path of frappe-runner.js."
            )
        })?;
    ensure!(
        path.is_absolute(),
        "The runner path must be absolute: {}",
        path.display()
    );
    Ok(path)
}

pub(crate) fn runner_arguments(runner: &Path, source: &IssueSource) -> Result<Vec<String>> {
    let text = |path: &Path| {
        path.to_str()
            .map(str::to_string)
            .with_context(|| format!("The path is not valid UTF-8: {}", path.display()))
    };
    let mut arguments = vec![
        text(runner)?,
        "run".to_string(),
        source.number.to_string(),
        "--repo-dir".to_string(),
        text(&source.root)?,
    ];
    // Without this the runner would load the issue with this number from another repository.
    if let Some(repo) = &source.repo {
        arguments.extend(["--repo".to_string(), repo.as_str().to_string()]);
    }
    Ok(arguments)
}

/// Where the runner keeps the record of a run by default. It resolves links in the project path
/// first, so `root` must already be canonical.
pub(crate) fn record_path(root: &Path, number: u64) -> Option<PathBuf> {
    let mut file_name = root.file_name()?.to_os_string();
    file_name.push(format!("-issue-{number}.json"));
    Some(root.parent()?.join(".frappe-runs").join(file_name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunStatus {
    Started,
    Ready,
    NeedsReview,
    PrOpened,
    NoChanges,
    AgentFailed,
    VerifyFailed,
    SiteFailed,
    ImportFailed,
    PushFailed,
    PrFailed,
    Error,
    Interrupted,
    #[serde(other)]
    Unknown,
}

impl RunStatus {
    pub fn title(self) -> &'static str {
        match self {
            Self::Started => "Run started",
            Self::Ready => "Branch ready",
            Self::NeedsReview => "Needs review",
            Self::PrOpened => "Draft PR opened",
            Self::NoChanges => "No changes",
            Self::AgentFailed => "Agent failed",
            Self::VerifyFailed => "Verify failed",
            Self::SiteFailed => "Site test failed",
            Self::ImportFailed => "Import failed",
            Self::PushFailed => "Push failed",
            Self::PrFailed => "PR failed",
            Self::Error => "Run failed",
            Self::Interrupted => "Run interrupted",
            Self::Unknown => "Run record not readable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunRecord {
    pub status: RunStatus,
    pub pull_request: Option<String>,
}

impl RunRecord {
    pub const UNREADABLE: Self = Self {
        status: RunStatus::Unknown,
        pull_request: None,
    };
}

/// Only the status and the PR link are used. Everything else in a record, including its error
/// text, can come from the issue or the agent.
pub(crate) fn parse_run_record(content: &[u8], number: u64) -> Result<RunRecord> {
    #[derive(Deserialize)]
    struct Record {
        issue: u64,
        status: RunStatus,
        pr: Option<String>,
    }

    let record: Record = serde_json::from_slice(content)?;
    ensure!(record.issue == number, "the record is for another issue");
    Ok(RunRecord {
        status: record.status,
        pull_request: record.pr.filter(|url| is_pull_request_url(url)),
    })
}

fn is_pull_request_url(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let Some((repo, number)) = path.split_once("/pull/") else {
        return false;
    };
    RepoName::parse(repo).is_ok()
        && !number.is_empty()
        && number.chars().all(|character| character.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_comes_from_the_setting_and_then_the_environment() -> Result<()> {
        let environment = || Some(OsString::from("/env/runner.js"));
        assert_eq!(
            runner_path(Some("/setting/runner.js"), environment())?,
            Path::new("/setting/runner.js")
        );
        for unset in [None, Some("")] {
            assert_eq!(
                runner_path(unset, environment())?,
                Path::new("/env/runner.js")
            );
        }
        assert!(runner_path(None, None).is_err());
        assert!(runner_path(None, Some(OsString::new())).is_err());
        assert!(runner_path(Some("runner.js"), environment()).is_err());
        assert!(runner_path(None, Some("./runner.js".into())).is_err());
        Ok(())
    }

    #[test]
    fn runner_gets_the_issue_the_folder_and_the_repo() -> Result<()> {
        let mut source = IssueSource {
            root: "/work/my $(app)".into(),
            repo: None,
            number: 42,
        };
        let runner = Path::new("/tools/runner.js");
        let expected = [
            "/tools/runner.js",
            "run",
            "42",
            "--repo-dir",
            "/work/my $(app)",
        ];
        assert_eq!(runner_arguments(runner, &source)?, expected);

        source.repo = Some(RepoName::parse("frappe/hrms")?);
        let arguments = runner_arguments(runner, &source)?;
        assert_eq!(arguments[..5], expected);
        assert_eq!(arguments[5..], ["--repo", "frappe/hrms"]);
        Ok(())
    }

    #[test]
    fn record_is_next_to_the_project() {
        assert_eq!(
            record_path(Path::new("/work/my.app"), 7).as_deref(),
            Some(Path::new("/work/.frappe-runs/my.app-issue-7.json"))
        );
        assert_eq!(record_path(Path::new("/"), 7), None);
    }

    #[test]
    fn every_runner_status_is_known() -> Result<()> {
        for status in [
            "started",
            "ready",
            "needs_review",
            "pr_opened",
            "no_changes",
            "agent_failed",
            "verify_failed",
            "site_failed",
            "import_failed",
            "push_failed",
            "pr_failed",
            "error",
            "interrupted",
        ] {
            let record = parse_run_record(
                format!(r#"{{"issue": 7, "status": "{status}", "title": "x"}}"#).as_bytes(),
                7,
            )?;
            assert_ne!(record.status, RunStatus::Unknown, "{status}");
        }
        let record = parse_run_record(br#"{"issue": 7, "status": "Run this now"}"#, 7)?;
        assert_eq!(record, RunRecord::UNREADABLE);
        Ok(())
    }

    #[test]
    fn records_of_another_issue_and_broken_records_are_refused() {
        for invalid in [
            &br#"{"issue": 8, "status": "ready"}"#[..],
            br#"{"status": "ready"}"#,
            br#"{"issue": 7"#,
            b"",
        ] {
            assert!(parse_run_record(invalid, 7).is_err());
        }
    }

    #[test]
    fn only_github_pull_request_links_are_kept() -> Result<()> {
        let link = |url: &str| -> Result<Option<String>> {
            let record = serde_json::json!({"issue": 7, "status": "pr_opened", "pr": url});
            Ok(parse_run_record(record.to_string().as_bytes(), 7)?.pull_request)
        };
        let valid = "https://github.com/frappe/hrms/pull/12";
        assert_eq!(link(valid)?.as_deref(), Some(valid));
        for invalid in [
            "",
            "http://github.com/frappe/hrms/pull/12",
            "https://github.com.evil.example/frappe/hrms/pull/12",
            "https://github.com@evil.example/frappe/hrms/pull/12",
            "https://evil.example/https://github.com/frappe/hrms/pull/12",
            "https://github.com/frappe/hrms/pull/",
            "https://github.com/frappe/hrms/pull/12/../../settings",
            "https://github.com/frappe/hrms/pull/12?x=1",
            "https://github.com/login/oauth/authorize",
            "https://github.com/../hrms/pull/12",
            "file:///Applications/Calculator.app",
            "zed://agent?prompt=x",
            "a pull request already exists:\nhttps://github.com/frappe/hrms/pull/12",
        ] {
            assert_eq!(link(invalid)?, None, "{invalid:?}");
        }
        Ok(())
    }
}
