//! What of the landings of a main line still stands at its newest commit, by
//! `git blame`. It only reads, and is asked only when a main line moved.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use tokio::task::JoinSet;

use crate::commands::{in_time, Commands, NotSaid};
use crate::git::{Commit, MainLine};
use crate::patterns::Patterns;

/// The bounds and spans of the model comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparing {
    /// The most files of a repository that are blamed.
    pub standing_files: usize,
    /// How many of them at once.
    pub blames_at_once: usize,
    /// The fewest turns, of those that went into landings, that a model is
    /// compared by.
    pub least_turns: u64,
    /// The fewest lines still there it is compared by.
    pub least_lines: u64,
    /// Work written to within these hours is still in work.
    pub busy_hours: u64,
    /// How long after a switch of the model its lines are counted.
    pub after_switch_secs: u64,
}

impl Comparing {
    /// Whether every one of them can be worked with.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let Self {
            standing_files,
            blames_at_once,
            least_turns,
            least_lines,
            busy_hours,
            after_switch_secs,
        } = *self;
        standing_files.min(blames_at_once) >= 1
            && least_turns.min(least_lines) >= 1
            && busy_hours.min(after_switch_secs) >= 1
    }
}

/// What an answer rests on: while it is the same, so is the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    /// The newest commit.
    pub tip: String,
    /// From when on the main line was read.
    pub from: DateTime<Utc>,
    /// The names the operator's landings carry.
    pub own_names: Vec<String>,
    /// The bounds.
    pub comparing: Comparing,
    /// The expressions of the files that are no code, as written.
    pub not_code: Vec<String>,
}

/// The lines of one landing, in the files that were read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stood {
    /// Those it brought.
    pub landed: u64,
    /// Of those, the ones still there.
    pub kept: u64,
}

/// What still stands of the landings of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// What it was made from.
    pub basis: Basis,
    /// The lines of each landing, by its commit.
    pub landings: HashMap<String, Stood>,
    /// The files read.
    pub files: usize,
    /// The files that were not: more than the bound, or git gave no answer.
    pub left_out: usize,
}

/// How a repository is asked.
pub struct Asking<'a> {
    /// The commands.
    pub commands: &'a Arc<dyn Commands>,
    /// The folder git keeps the repository in.
    pub common: &'a Path,
    /// The files that are no code.
    pub not_code: &'a Patterns,
    /// The time limit of one command.
    pub limit: Duration,
}

/// What still stands of the landings `wanted` of `line`.
///
/// # Errors
///
/// git gave no answer about the commits or the files. A single file it gives
/// none about is left out, and counted.
pub async fn standing(
    asking: &Asking<'_>,
    line: &MainLine,
    wanted: &[&Commit],
    basis: Basis,
) -> Result<Standing, NotSaid> {
    let mut answer = Standing {
        landings: HashMap::new(),
        files: 0,
        left_out: 0,
        basis,
    };
    let Some(oldest) = line.commits.last().filter(|_| !wanted.is_empty()) else {
        return Ok(answer);
    };
    let members = members(asking, line, oldest).await?;
    let there = there(asking, &line.tip).await?;
    let mut files = touched(line, wanted);
    files.retain(|file| there.contains(file) && !asking.not_code.find(file));
    let past = files.iter().skip(answer.basis.comparing.standing_files);
    let mut left_out: BTreeSet<String> = past.cloned().collect();
    files.retain(|file| !left_out.contains(file));
    let at_once = answer.basis.comparing.blames_at_once;
    // Each is unread until its answer is there.
    let mut unread = files.clone();
    let blamed = blame(asking, &members.since(), &line.tip, (files, at_once)).await;
    let mut kept: HashMap<&str, u64> = HashMap::new();
    for (file, lines) in blamed {
        let Ok(lines) = lines else { continue };
        unread.remove(&file);
        answer.files += 1;
        for (commit, lines) in lines {
            if let Some(landing) = members.landing_of.get(&commit) {
                *kept.entry(landing).or_default() += lines;
            }
        }
    }
    left_out.extend(unread);
    for commit in wanted {
        let read = commit.files.iter().filter(|touched| {
            !asking.not_code.find(&touched.path) && !left_out.contains(&touched.path)
        });
        let landed = read.map(|touched| touched.added).sum();
        let kept = kept.get(commit.id.as_str()).copied().unwrap_or(0);
        // git counts the lines of a file without a last line end otherwise in
        // blame than in log: never more is kept than landed.
        let kept = kept.min(landed);
        let stood = Stood { landed, kept };
        answer.landings.insert(commit.id.clone(), stood);
    }
    answer.left_out = left_out.len();
    Ok(answer)
}

/// Which landing brought each commit.
struct Members {
    landing_of: HashMap<String, String>,
    /// When the oldest of them was made, in seconds.
    oldest: i64,
}

impl Members {
    /// From when on blame has to look.
    fn since(&self) -> String {
        format!("--since=@{} +0000", self.oldest)
    }
}

/// The commits each landing of `line` brought: a merge brings those of its
/// branch. One question for all of them.
async fn members(
    asking: &Asking<'_>,
    line: &MainLine,
    oldest: &Commit,
) -> Result<Members, NotSaid> {
    let before = oldest.parents.first().map(|parent| format!("^{parent}"));
    let mut args = vec!["rev-list", "--timestamp", "--parents", &line.tip];
    args.extend(before.as_deref());
    args.push("--");
    let asked = asking.commands.git(asking.common, &args);
    let said = in_time(asking.limit, asked).await?;
    let mut parents: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut oldest = i64::MAX;
    for commit in said.lines() {
        let mut words = commit.split(' ');
        let at = words.next().and_then(|at| at.parse().ok());
        let (Some(at), Some(id)) = (at, words.next()) else {
            return Err(NotSaid::Form);
        };
        oldest = oldest.min(at);
        parents.insert(id, words.collect());
    }
    let mut landing_of: HashMap<String, String> = HashMap::new();
    for landing in line.commits.iter().rev() {
        let mut next = vec![landing.id.as_str()];
        while let Some(id) = next.pop() {
            let Some(parents) = parents.get(id).filter(|_| !landing_of.contains_key(id)) else {
                continue;
            };
            landing_of.insert(id.to_string(), landing.id.clone());
            next.extend(parents);
        }
    }
    Ok(Members { landing_of, oldest })
}

/// Every file at the newest commit.
async fn there(asking: &Asking<'_>, tip: &str) -> Result<BTreeSet<String>, NotSaid> {
    let args = ["ls-tree", "-r", "--name-only", tip, "--"];
    let asked = asking.commands.git(asking.common, &args);
    let said = in_time(asking.limit, asked).await?;
    Ok(said.lines().map(str::to_string).collect())
}

/// The files the landings `wanted` touched, and what those are called since.
fn touched(line: &MainLine, wanted: &[&Commit]) -> BTreeSet<String> {
    let wanted: BTreeSet<&str> = wanted.iter().map(|commit| commit.id.as_str()).collect();
    let mut files = BTreeSet::new();
    for commit in line.commits.iter().rev() {
        let is_wanted = wanted.contains(commit.id.as_str());
        for touched in &commit.files {
            let was = touched.was.as_ref();
            if is_wanted || was.is_some_and(|was| files.contains(was)) {
                files.insert(touched.path.clone());
            }
        }
    }
    files
}

/// The lines of a file by the commit that brought them, or why git did not
/// say.
type Lines = Result<HashMap<String, u64>, NotSaid>;

/// What blame says of each of `files`, `at_once` of them at a time. Dropped,
/// as at a stop, it ends those that run.
async fn blame(
    asking: &Asking<'_>,
    since: &str,
    tip: &str,
    (files, at_once): (BTreeSet<String>, usize),
) -> Vec<(String, Lines)> {
    let mut blamed = Vec::with_capacity(files.len());
    let mut running = JoinSet::new();
    let mut waiting = files.into_iter();
    let one = |file: String| {
        let commands = Arc::clone(asking.commands);
        let (common, limit) = (asking.common.to_path_buf(), asking.limit);
        let (since, tip) = (since.to_string(), tip.to_string());
        async move {
            let args = [
                "blame",
                "-l",
                "-s",
                "--root",
                "--no-textconv",
                &since,
                &tip,
                "--",
                &file,
            ];
            let said = in_time(limit, commands.git(&common, &args)).await;
            (file, said.map(|said| by_commit(&said)))
        }
    };
    for file in waiting.by_ref().take(at_once) {
        running.spawn(one(file));
    }
    while let Some(ended) = running.join_next().await {
        // One that panicked gives nothing, and its file stays unread.
        blamed.extend(ended);
        if let Some(file) = waiting.next() {
            running.spawn(one(file));
        }
    }
    blamed
}

/// How many lines each commit has in what blame printed. A line that is older
/// than was asked for begins with `^` and is of no landing.
fn by_commit(said: &str) -> HashMap<String, u64> {
    let mut lines: HashMap<String, u64> = HashMap::new();
    let ids = said.lines().filter_map(|line| line.split(' ').next());
    for id in ids.filter(|id| !id.starts_with('^')) {
        *lines.entry(id.to_string()).or_default() += 1;
    }
    lines
}
