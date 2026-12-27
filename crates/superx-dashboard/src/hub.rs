//! Pull requests and issues, as GitHub lists them.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::commands::{in_time, parsed, Commands, NotSaid};

/// What a list is asked for: at most so many, with these fields.
struct List {
    of: [&'static str; 4],
    most: &'static str,
    fields: &'static str,
}

const OPEN: List = List {
    of: ["pr", "list", "--state", "open"],
    most: "100",
    fields:
        "number,title,isDraft,headRefName,createdAt,additions,deletions,mergeable,statusCheckRollup",
};
const MERGED: List = List {
    of: ["pr", "list", "--state", "merged"],
    most: "100",
    fields: "number,title,isDraft,headRefName,createdAt,additions,deletions,mergeable,statusCheckRollup,mergedAt,mergeCommit",
};
const CLOSED: List = List {
    of: ["pr", "list", "--state", "closed"],
    most: "100",
    fields: "number,title,headRefName,createdAt,closedAt,mergedAt",
};
const ISSUES: List = List {
    of: ["issue", "list", "--state", "all"],
    most: "1000",
    fields: "number,title,state,closedAt",
};

/// How the checks of a pull request came out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Checks {
    /// Passed, or needed not run.
    pub passed: u64,
    /// Failed.
    pub failed: u64,
    /// Under way.
    pub running: u64,
}

impl Checks {
    /// All of them.
    #[must_use]
    pub fn all(self) -> u64 {
        self.passed + self.failed + self.running
    }
}

/// A pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
    /// The branch it is of.
    pub branch: String,
    /// When it was opened.
    pub opened: DateTime<Utc>,
    /// What became of it.
    pub is: Became,
    /// Lines added and removed.
    pub lines: (u64, u64),
    /// Its checks.
    pub checks: Checks,
}

/// What became of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Became {
    /// It is open.
    Open {
        /// It is not ready to be looked at.
        is_draft: bool,
        /// It does not go together with the main line.
        conflicts: bool,
    },
    /// It was merged as this commit.
    Merged {
        /// When.
        at: DateTime<Utc>,
        /// The commit's hash.
        commit: Option<String>,
    },
    /// It was closed and not merged.
    Closed {
        /// When.
        at: Option<DateTime<Utc>>,
    },
}

/// An issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
}

/// What GitHub says of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hub {
    /// Its pull requests: open, merged and closed ones.
    pub pulls: Vec<Pull>,
    /// Its issues.
    pub issues: Vec<Issue>,
    /// Whether a list was full, so that some may be missing.
    pub is_part: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPull {
    number: u64,
    title: String,
    head_ref_name: String,
    created_at: DateTime<Utc>,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    additions: u64,
    #[serde(default)]
    deletions: u64,
    mergeable: Option<String>,
    status_check_rollup: Option<Vec<RawCheck>>,
    closed_at: Option<DateTime<Utc>>,
    merged_at: Option<DateTime<Utc>>,
    merge_commit: Option<RawCommit>,
}

#[derive(Deserialize)]
struct RawCommit {
    oid: String,
}

/// A check run has a status and a conclusion, a commit status a state alone.
#[derive(Deserialize)]
struct RawCheck {
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
}

#[derive(Deserialize)]
struct RawIssue {
    number: u64,
    title: String,
}

fn checks(raw: Option<&[RawCheck]>) -> Checks {
    let mut checks = Checks::default();
    for check in raw.unwrap_or(&[]) {
        let is_over = check
            .status
            .as_deref()
            .is_none_or(|status| status == "COMPLETED");
        let said = check.state.as_deref().or(check.conclusion.as_deref());
        match said.filter(|_| is_over) {
            Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => checks.passed += 1,
            None | Some("" | "PENDING" | "EXPECTED") => checks.running += 1,
            Some(_) => checks.failed += 1,
        }
    }
    checks
}

/// Which list a pull request came from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Open,
    Merged,
    Closed,
}

fn pull(raw: RawPull, from: From) -> Option<Pull> {
    let is = match (from, raw.merged_at) {
        (From::Open, _) => Became::Open {
            is_draft: raw.is_draft,
            conflicts: raw.mergeable.as_deref() == Some("CONFLICTING"),
        },
        (From::Merged, Some(at)) => Became::Merged {
            at,
            commit: raw.merge_commit.map(|commit| commit.oid),
        },
        // The list of the closed ones has the merged ones too.
        (From::Closed, Some(_)) => return None,
        (From::Merged | From::Closed, None) => Became::Closed { at: raw.closed_at },
    };
    Some(Pull {
        checks: checks(raw.status_check_rollup.as_deref()),
        number: raw.number,
        title: raw.title,
        branch: raw.head_ref_name,
        opened: raw.created_at,
        is,
        lines: (raw.additions, raw.deletions),
    })
}

/// The rows of a list, and whether there may be more.
async fn ask<T: DeserializeOwned>(
    commands: &dyn Commands,
    repository: &str,
    list: &List,
    limit: Duration,
) -> Result<(Vec<T>, bool), NotSaid> {
    let mut args = list.of.to_vec();
    args.extend([
        "--limit",
        list.most,
        "--repo",
        repository,
        "--json",
        list.fields,
    ]);
    let rows: Vec<T> = parsed(&in_time(limit, commands.gh(&args)).await?)?;
    let is_full = rows.len().to_string() == list.most;
    Ok((rows, is_full))
}

/// The pull requests and issues of `repository`, `owner/name`: four questions,
/// one after the other, each under `limit`.
///
/// # Errors
///
/// A question failed: what is known of the others is let go, so that the
/// answer is of one moment.
pub async fn read(
    commands: &dyn Commands,
    repository: &str,
    limit: Duration,
) -> Result<Hub, NotSaid> {
    let mut hub = Hub::default();
    for (list, from) in [
        (&OPEN, From::Open),
        (&MERGED, From::Merged),
        (&CLOSED, From::Closed),
    ] {
        let (rows, is_full) = ask::<RawPull>(commands, repository, list, limit).await?;
        hub.is_part |= is_full;
        hub.pulls
            .extend(rows.into_iter().filter_map(|raw| pull(raw, from)));
    }
    let (issues, is_full) = ask::<RawIssue>(commands, repository, &ISSUES, limit).await?;
    hub.is_part |= is_full;
    let issue = |raw: RawIssue| Issue {
        number: raw.number,
        title: raw.title,
    };
    hub.issues = issues.into_iter().map(issue).collect();
    Ok(hub)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_passed_failed_or_is_under_way() {
        let of = |text: &str| checks(Some(&parsed::<Vec<RawCheck>>(text).expect("checks")));
        let all = of(
            r#"[{"status":"COMPLETED","conclusion":"SUCCESS"},{"status":"COMPLETED","conclusion":"SKIPPED"},
            {"status":"COMPLETED","conclusion":"NEUTRAL"},{"state":"SUCCESS"},{"status":"COMPLETED","conclusion":"FAILURE"},
            {"status":"COMPLETED","conclusion":"CANCELLED"},{"state":"ERROR"},{"status":"IN_PROGRESS","conclusion":""},
            {"status":"QUEUED"},{"state":"PENDING"}]"#,
        );
        assert_eq!(
            all,
            Checks {
                passed: 4,
                failed: 3,
                running: 3
            }
        );
        assert_eq!(all.all(), 10);
        assert_eq!(checks(None), Checks::default());
    }
}
