//! What the commits of a main line say: whose each landing is, of which task,
//! and which were taken out again.

use chrono::{DateTime, Utc};

use crate::facts::Text;
use crate::git::{Commit, MainLine};
use crate::hub::{Became, Hub};
use crate::patterns::Patterns;
use crate::product::task_of;

/// One landing: a commit on the main line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    /// The commit's hash.
    pub id: String,
    /// When it landed.
    pub at: DateTime<Utc>,
    /// Its first line.
    pub subject: String,
    /// Whether it is the operator's.
    pub is_own: bool,
    /// Its task; none when it has none.
    pub task: Option<Text>,
    /// Lines added.
    pub added: u64,
    /// Lines removed.
    pub removed: u64,
    /// When it was taken out again.
    pub taken_out: Option<DateTime<Utc>>,
    /// Whether it only took out another.
    pub takes_out: bool,
}

impl Landing {
    /// The lines it brought that are still there: none for one that was taken
    /// out, and for the one that took it out.
    #[must_use]
    pub fn stayed(&self) -> i64 {
        if self.takes_out || self.taken_out.is_some() {
            return 0;
        }
        let count = |lines: u64| i64::try_from(lines).unwrap_or(i64::MAX);
        count(self.added).saturating_sub(count(self.removed))
    }
}

/// What tells whose a landing is, and of which task.
pub struct Known<'a> {
    /// The names the operator's commits carry.
    pub own_names: &'a [&'a str],
    /// What GitHub says of the repository.
    pub hub: Option<&'a Hub>,
    /// How a task is found in a name.
    pub patterns: &'a Patterns,
    /// Whether a task is one of this product.
    pub is_task: &'a dyn Fn(&str) -> bool,
}

/// The landings of a main line, the oldest first.
#[must_use]
pub fn landings(line: &MainLine, known: &Known<'_>) -> Vec<Landing> {
    let commits: Vec<&Commit> = line.commits.iter().rev().collect();
    let takers = takers(&commits);
    let at_of = |place: usize| commits.get(place).map(|commit| commit.at);
    let landing = |(place, commit): (usize, &&Commit)| Landing {
        id: commit.id.clone(),
        at: commit.at,
        subject: commit.subject.clone(),
        is_own: known.own_names.contains(&commit.author.as_str()),
        task: task(commit, &line.name, known),
        added: commit.added,
        removed: commit.removed,
        taken_out: takers.of.get(place).copied().flatten().and_then(at_of),
        takes_out: takers.all.contains(&place),
    };
    commits.iter().enumerate().map(landing).collect()
}

/// The task of a landing: of the pull request that was merged as it, else of
/// the branch its first line names, else the first task of the product there.
fn task(commit: &Commit, main_line: &str, known: &Known<'_>) -> Option<Text> {
    let is_this = |became: &Became| match became {
        Became::Merged { commit: id, .. } => id.as_ref() == Some(&commit.id),
        Became::Open { .. } | Became::Closed { .. } => false,
    };
    let pulls = known.hub.map_or(&[][..], |hub| hub.pulls.as_slice());
    let of_pull = pulls.iter().find(|pull| is_this(&pull.is));
    let branch = of_pull.map(|pull| pull.branch.as_str());
    if let Some(branch) = branch.or_else(|| merged_branch(&commit.subject)) {
        return task_of(branch, Some(main_line), known.patterns);
    }
    let mut named = known.patterns.every(&commit.subject);
    named.find(|task| (known.is_task)(task)).map(Into::into)
}

/// The branch a merge names, in the words of GitHub or of Bitbucket.
fn merged_branch(subject: &str) -> Option<&str> {
    if let Some(rest) = subject.strip_prefix("Merge pull request #") {
        let (_, from) = rest.split_once(" from ")?;
        return Some(from.split_once('/')?.1.trim());
    }
    let rest = subject.strip_prefix("Merged in ")?;
    let (branch, _) = rest.split_once(" (pull request #")?;
    Some(branch.trim())
}

/// Which commit took out which, by their places.
#[derive(Debug, Default, PartialEq, Eq)]
struct Takers {
    /// For each commit, the one that took it out.
    of: Vec<Option<usize>>,
    /// Every commit that took out another.
    all: Vec<usize>,
}

/// Who took out whom, of `commits`, the oldest first. One that is taken out
/// itself no longer takes out anything: what it took out is back.
fn takers(commits: &[&Commit]) -> Takers {
    let mut takers = Takers {
        of: vec![None; commits.len()],
        all: Vec::new(),
    };
    for (place, commit) in commits.iter().enumerate() {
        let (before, _) = commits.split_at(place);
        let mut out = went_back(commit, before);
        out.extend(reverted(commit, before));
        if out.is_empty() && !says_reverted(commit) {
            continue;
        }
        for taken in &mut takers.of {
            if taken.is_some_and(|by| out.contains(&by)) {
                *taken = None;
            }
        }
        for (_, taken) in takers
            .of
            .iter_mut()
            .enumerate()
            .filter(|(n, _)| out.contains(n))
        {
            *taken = Some(place);
        }
        takers.all.push(place);
    }
    takers
}

/// The places between `commit` and the last one before it that held the same,
/// when that is not the one right before.
fn went_back(commit: &Commit, before: &[&Commit]) -> Vec<usize> {
    let same = before
        .iter()
        .rposition(|earlier| earlier.tree == commit.tree);
    same.map_or_else(Vec::new, |same| (same + 1..before.len()).collect())
}

/// What git writes in the text of a revert, before the hash.
const REVERTS: &str = "This reverts commit ";

fn says_reverted(commit: &Commit) -> bool {
    commit.body.contains(REVERTS)
}

/// The places of the commits the text of `commit` says it reverts.
fn reverted(commit: &Commit, before: &[&Commit]) -> Vec<usize> {
    let named = commit.body.split(REVERTS).skip(1);
    let hash =
        |rest: &str| -> String { rest.chars().take_while(char::is_ascii_hexdigit).collect() };
    let hashes: Vec<String> = named.map(hash).filter(|hash| !hash.is_empty()).collect();
    let is_named = |earlier: &Commit| hashes.iter().any(|hash| earlier.id.starts_with(hash));
    let places = before.iter().enumerate();
    places
        .filter(|(_, earlier)| is_named(earlier))
        .map(|(place, _)| place)
        .collect()
}

#[cfg(test)]
#[path = "tests/landings.rs"]
mod tests;
