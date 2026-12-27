//! Pure data for the issues panel: what to ask `gh` for and how to read what comes back.

use std::{io::Read, path::PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

/// Project file that may name the GitHub repository. It belongs to the opened repository, so its
/// content is untrusted.
pub(crate) const PROJECT_FILE: &str = ".frappe-ide.json";
const MAX_PROJECT_FILE_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct IssueLabel {
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Issue {
    pub number: u64,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub labels: Vec<IssueLabel>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum IssueState {
    #[default]
    Open,
    Closed,
    All,
}

impl IssueState {
    pub const ALL: [Self; 3] = [Self::Open, Self::Closed, Self::All];

    pub fn title(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Closed => "Closed",
            Self::All => "All",
        }
    }

    fn gh_value(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::All => "all",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IssueFilter {
    pub state: IssueState,
    pub assigned_to_me: bool,
    pub label: Option<String>,
}

pub(crate) fn label_from_text(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A validated `owner/name`. Hosts and URLs are rejected, so an opened repository cannot direct
/// `gh` to another server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RepoName(String);

impl RepoName {
    pub fn parse(value: &str) -> Result<Self> {
        let is_valid = value.split_once('/').is_some_and(|(owner, name)| {
            // Underscores occur in the owner names of GitHub Enterprise managed users.
            let owner_is_valid = (1..=39).contains(&owner.len())
                && !owner.starts_with('-')
                && !owner.ends_with('-')
                && owner
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "-_".contains(character));
            let name_is_valid = (1..=100).contains(&name.len())
                && name != "."
                && name != ".."
                && name.chars().all(|character| {
                    character.is_ascii_alphanumeric() || "-_.".contains(character)
                });
            owner_is_valid && name_is_valid
        });
        ensure!(
            is_valid,
            "`repo` must have the form `owner/name`, for example `frappe/erpnext`"
        );
        Ok(Self(value.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Never reads more than the limit, even when the file grows after its size was looked up.
pub(crate) fn read_project_file(reader: impl Read) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    reader
        .take(MAX_PROJECT_FILE_BYTES + 1)
        .read_to_end(&mut content)?;
    ensure!(
        content.len() as u64 <= MAX_PROJECT_FILE_BYTES,
        "it is too large"
    );
    Ok(content)
}

/// Reads only the `repo` key of the project file; every other key is ignored.
pub(crate) fn parse_repo_override(content: &[u8]) -> Result<Option<RepoName>> {
    #[derive(Deserialize)]
    struct ProjectFile {
        repo: Option<String>,
    }

    // Parsing the value first rejects arrays, which serde would accept for a struct.
    let object: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(content)?;
    let file: ProjectFile = serde_json::from_value(object.into())
        .ok()
        .context("`repo` must be a string")?;
    file.repo.as_deref().map(RepoName::parse).transpose()
}

#[derive(Clone, Debug)]
pub(crate) struct IssueQuery {
    pub root: PathBuf,
    pub repo: Option<RepoName>,
    pub filter: IssueFilter,
}

pub(crate) fn gh_arguments(repo: Option<&RepoName>, filter: &IssueFilter) -> Vec<String> {
    let mut arguments = vec![
        "issue".to_string(),
        "list".to_string(),
        format!("--state={}", filter.state.gh_value()),
        "--limit=50".to_string(),
        "--json=number,title,url,labels".to_string(),
    ];
    if filter.assigned_to_me {
        arguments.push("--assignee=@me".to_string());
    }
    if let Some(label) = &filter.label {
        // `gh` reads the value as a CSV record of labels.
        if label.contains([',', '"']) {
            arguments.push(format!("--label=\"{}\"", label.replace('"', "\"\"")));
        } else {
            arguments.push(format!("--label={label}"));
        }
    }
    if let Some(repo) = repo {
        arguments.push(format!("--repo={}", repo.as_str()));
    }
    arguments
}

pub(crate) fn parse_issues(output: &[u8]) -> Result<Vec<Issue>> {
    serde_json::from_slice(output).context("parsing `gh` output")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(value: &str) -> Option<RepoName> {
        RepoName::parse(value).ok()
    }

    #[test]
    fn default_filter_lists_open_issues() {
        assert_eq!(
            gh_arguments(None, &IssueFilter::default()),
            [
                "issue",
                "list",
                "--state=open",
                "--limit=50",
                "--json=number,title,url,labels",
            ]
        );
    }

    #[test]
    fn every_filter_and_the_repo_reach_gh() {
        let filter = IssueFilter {
            state: IssueState::All,
            assigned_to_me: true,
            label: Some("good first issue".into()),
        };
        assert_eq!(
            gh_arguments(repo("frappe/erpnext").as_ref(), &filter),
            [
                "issue",
                "list",
                "--state=all",
                "--limit=50",
                "--json=number,title,url,labels",
                "--assignee=@me",
                "--label=good first issue",
                "--repo=frappe/erpnext",
            ]
        );
        let closed = IssueFilter {
            state: IssueState::Closed,
            ..IssueFilter::default()
        };
        assert!(gh_arguments(None, &closed).contains(&"--state=closed".to_string()));
    }

    #[test]
    fn label_is_one_csv_value_for_gh() {
        let argument = |label: &str| {
            let filter = IssueFilter {
                label: Some(label.into()),
                ..IssueFilter::default()
            };
            gh_arguments(None, &filter).pop()
        };
        assert_eq!(argument("a,b").as_deref(), Some("--label=\"a,b\""));
        assert_eq!(
            argument("say \"hi\"").as_deref(),
            Some("--label=\"say \"\"hi\"\"\"")
        );
        assert_eq!(argument("--web").as_deref(), Some("--label=--web"));
    }

    #[test]
    fn label_text_is_trimmed_and_blank_means_no_filter() {
        assert_eq!(label_from_text("  bug "), Some("bug".to_string()));
        assert_eq!(label_from_text("   "), None);
    }

    #[test]
    fn repo_name_accepts_only_owner_slash_name() {
        for valid in [
            "frappe/erpnext",
            "a/b",
            "my-org/my.repo_1",
            "user_corp/.github",
        ] {
            assert_eq!(repo(valid).as_ref().map(RepoName::as_str), Some(valid));
        }
        let long_owner = format!("{}/name", "a".repeat(40));
        let long_name = format!("owner/{}", "a".repeat(101));
        for invalid in [
            "",
            "frappe",
            "/erpnext",
            "frappe/",
            "evil.example/owner/name",
            "https://github.com/frappe/erpnext",
            "-owner/name",
            "owner-/name",
            "own.er/name",
            "owner/.",
            "owner/..",
            "../name",
            "owner/name --web",
            " owner/name",
            "owner/name\n",
            "owner/näme",
            "owner/$(id)",
            long_owner.as_str(),
            long_name.as_str(),
        ] {
            assert!(repo(invalid).is_none(), "{invalid:?} must be rejected");
        }
    }

    #[test]
    fn repo_override_comes_from_the_repo_key_only() -> anyhow::Result<()> {
        assert_eq!(
            parse_repo_override(br#"{"bench": "/x", "repo": "frappe/hrms"}"#)?,
            repo("frappe/hrms")
        );
        assert_eq!(parse_repo_override(br#"{"site": "a.localhost"}"#)?, None);
        assert_eq!(parse_repo_override(br#"{"repo": null}"#)?, None);
        for invalid in [
            &br#"{"repo": "a/b/c"}"#[..],
            br#"{"repo": 7}"#,
            br#"{"repo": ["a/b"]}"#,
            b"[]",
            b"{",
        ] {
            assert!(parse_repo_override(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn project_file_reads_stop_at_the_limit() -> anyhow::Result<()> {
        let limit = MAX_PROJECT_FILE_BYTES as usize;
        assert_eq!(read_project_file(&vec![b' '; limit][..])?.len(), limit);
        assert!(read_project_file(&vec![b' '; limit + 1][..]).is_err());
        assert!(read_project_file(std::io::repeat(b' ')).is_err());
        Ok(())
    }

    #[test]
    fn issues_are_parsed_from_gh_json() -> anyhow::Result<()> {
        let issues = parse_issues(
            br#"[{"number": 7, "title": "Broken", "url": "https://github.com/a/b/issues/7",
                 "labels": [{"id": "x", "name": "bug", "color": "f00"}]},
                {"number": 8, "title": "Plain", "url": "https://github.com/a/b/issues/8"}]"#,
        )?;
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].number, 7);
        assert_eq!(issues[0].title, "Broken");
        assert_eq!(issues[0].labels[0].name, "bug");
        assert!(issues[1].labels.is_empty());
        assert!(parse_issues(b"not json").is_err());
        Ok(())
    }
}
