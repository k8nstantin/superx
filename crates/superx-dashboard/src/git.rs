//! What git says of a repository on this Mac. It only reads: nothing is
//! fetched and nothing written.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::commands::{Commands, NotSaid};

/// Between two fields of a commit, and before each commit.
const FIELD: char = '\u{1f}';
const COMMIT: char = '\u{1e}';
/// A commit as it is asked for: hash, tree, parents, author, time, subject and
/// body, each ended by [`FIELD`].
const FORMAT: &str = "--format=%x1e%H%x1f%T%x1f%P%x1f%an%x1f%cI%x1f%s%x1f%b%x1f";

/// A repository, seen from any folder in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The folder git keeps it in, the same for all its worktrees.
    pub common: PathBuf,
    /// The address of its origin.
    pub origin: Option<String>,
    /// Whose name its commits carry, here.
    pub user: Option<String>,
}

/// One commit of a main line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Its hash.
    pub id: String,
    /// The hash of what it holds.
    pub tree: String,
    /// Whether it has a parent here.
    pub has_parent: bool,
    /// Its author's name.
    pub author: String,
    /// When it was made.
    pub at: DateTime<Utc>,
    /// Its first line.
    pub subject: String,
    /// The rest of its text.
    pub body: String,
    /// Lines added.
    pub added: u64,
    /// Lines removed.
    pub removed: u64,
}

/// The main line of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainLine {
    /// The name it was asked for by.
    asked: String,
    /// Its full name: what `origin/HEAD` points to, and not that.
    pub name: String,
    /// Its newest commit.
    pub tip: String,
    /// From when on it was read.
    pub from: DateTime<Utc>,
    /// Its first parents, the newest first.
    pub commits: Vec<Commit>,
    /// When this Mac last fetched it, as far as that is known.
    pub fetched: Option<DateTime<Utc>>,
}

#[cfg(test)]
impl MainLine {
    /// One with these commits, the newest first.
    pub(crate) fn made(commits: Vec<Commit>) -> Self {
        Self {
            asked: "main".into(),
            name: "refs/heads/main".into(),
            tip: commits
                .first()
                .map_or_else(String::new, |tip| tip.id.clone()),
            from: DateTime::UNIX_EPOCH,
            commits,
            fetched: None,
        }
    }
}

/// The repository `folder` is in; none when it is in none.
///
/// # Errors
///
/// git is not there or did not answer in time.
pub async fn repository(
    commands: &dyn Commands,
    folder: &Path,
) -> Result<Option<Repository>, NotSaid> {
    let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = match commands.git(folder, &args).await {
        Ok(said) => PathBuf::from(said.trim_end_matches('\n')),
        Err(NotSaid::Refused(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let origin = setting(commands, folder, "remote.origin.url").await?;
    let user = setting(commands, folder, "user.name").await?;
    Ok(Some(Repository {
        common,
        origin,
        user,
    }))
}

/// A setting of a repository; none when it has none of that name.
async fn setting(
    commands: &dyn Commands,
    folder: &Path,
    name: &str,
) -> Result<Option<String>, NotSaid> {
    match commands.git(folder, &["config", "--get", name]).await {
        Ok(said) => Ok(Some(said.trim().to_string()).filter(|value| !value.is_empty())),
        Err(NotSaid::Refused(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The main line of the repository at `folder` from `from` on: `wanted`, when
/// the operator names one, else origin's own, else `origin/main`, else `main`.
/// `before` is what was read last: with the same newest commit it is given
/// back, and the commits are not read again.
///
/// # Errors
///
/// None of them is there, or git failed.
pub async fn main_line(
    commands: &dyn Commands,
    folder: &Path,
    wanted: Option<&str>,
    from: DateTime<Utc>,
    before: Option<&MainLine>,
) -> Result<MainLine, NotSaid> {
    let (asked, tip) = tip(commands, folder, wanted).await?;
    let fetched = fetched(folder).await;
    if let Some(before) = before.filter(|b| b.tip == tip && b.asked == asked && b.from == from) {
        return Ok(MainLine {
            fetched,
            ..before.clone()
        });
    }
    let since = format!("--since={}", from.to_rfc3339());
    let args = [
        "log",
        "--no-textconv",
        "--no-ext-diff",
        "--first-parent",
        "-m",
        "--numstat",
        FORMAT,
        &since,
        &tip,
        "--",
    ];
    let said = commands.git(folder, &args).await?;
    let mut commits = commits(&said).ok_or(NotSaid::Form)?;
    let args = ["rev-parse", "--is-shallow-repository"];
    if commands.git(folder, &args).await?.trim() == "true" {
        // Where a shallow clone's history stops, a commit reads as if it had
        // brought every file there is.
        commits.retain(|commit| commit.has_parent);
    }
    let args = [
        "rev-parse",
        "--symbolic-full-name",
        "--end-of-options",
        &asked,
    ];
    let full = commands.git(folder, &args).await?;
    // A commit named by its hash has no name.
    let name = full.lines().last().filter(|name| !name.is_empty());
    Ok(MainLine {
        name: name.unwrap_or(&asked).to_string(),
        asked,
        tip,
        from,
        commits,
        fetched,
    })
}

/// The first of the names that is there, and its newest commit.
async fn tip(
    commands: &dyn Commands,
    folder: &Path,
    wanted: Option<&str>,
) -> Result<(String, String), NotSaid> {
    let names: Vec<&str> = match wanted {
        Some(name) => vec![name],
        None => vec!["refs/remotes/origin/HEAD", "origin/main", "refs/heads/main"],
    };
    let mut failed = NotSaid::Refused("it has no main line".to_string());
    for name in names {
        let commit = format!("{name}^{{commit}}");
        let args = ["rev-parse", "-q", "--verify", "--end-of-options", &commit];
        match commands.git(folder, &args).await {
            Ok(said) => return Ok((name.to_string(), said.trim().to_string())),
            Err(NotSaid::Refused(_)) => {}
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

/// When something was last fetched into the repository git keeps at `common`:
/// git writes that file at every fetch.
async fn fetched(common: &Path) -> Option<DateTime<Utc>> {
    let file = tokio::fs::metadata(common.join("FETCH_HEAD")).await.ok()?;
    Some(file.modified().ok()?.into())
}

/// The commits of an answer to [`FORMAT`] with `--numstat`; none when one is
/// not of its form.
fn commits(said: &str) -> Option<Vec<Commit>> {
    said.split(COMMIT)
        .filter(|commit| !commit.trim().is_empty())
        .map(commit)
        .collect()
}

fn commit(text: &str) -> Option<Commit> {
    let mut fields = text.splitn(8, FIELD);
    let mut next = || fields.next();
    let (id, tree, parents, author) = (next()?, next()?, next()?, next()?);
    let (at, subject, body, files) = (next()?, next()?, next()?, next()?);
    let (mut added, mut removed) = (0_u64, 0_u64);
    for line in files.lines() {
        let mut counts = line.split('\t');
        // A file git has no count for has "-" there and adds none.
        let mut count = || {
            counts
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0)
        };
        added = added.saturating_add(count());
        removed = removed.saturating_add(count());
    }
    Some(Commit {
        id: id.to_string(),
        tree: tree.to_string(),
        has_parent: !parents.is_empty(),
        author: author.to_string(),
        at: DateTime::parse_from_rfc3339(at).ok()?.to_utc(),
        subject: subject.to_string(),
        body: body.trim().to_string(),
        added,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_is_read_with_its_lines_and_a_file_without_a_count_adds_none() {
        let said = "\u{1e}c1\u{1f}t1\u{1f}p1 p2\u{1f}Ann\u{1f}2026-12-24T10:07:00-04:00\u{1f}kite: a tail (#7)\u{1f}one\ntwo\n\u{1f}\n\n10\t2\ta.rs\n-\t-\tb.png\n3\t0\tc d.md\n\u{1e}c0\u{1f}t0\u{1f}\u{1f}Bo\u{1f}2026-12-23T10:07:00Z\u{1f}first\u{1f}\u{1f}\n";
        let read = commits(said).expect("commits");
        let [first, second] = <&[Commit; 2]>::try_from(read.as_slice()).expect("two");
        assert_eq!((first.added, first.removed), (13, 2));
        assert_eq!(
            (first.subject.as_str(), first.body.as_str()),
            ("kite: a tail (#7)", "one\ntwo")
        );
        assert_eq!(first.at.to_rfc3339(), "2026-12-24T14:07:00+00:00");
        assert!(first.has_parent && !second.has_parent);
        assert_eq!((second.added, second.removed), (0, 0));
    }

    #[test]
    fn half_an_answer_is_none() {
        assert_eq!(commits(""), Some(Vec::new()));
        assert_eq!(commits("\u{1e}c1\u{1f}t1\u{1f}p1"), None);
    }
}
