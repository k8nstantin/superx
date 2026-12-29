//! The section Code: what was written, in which languages, files and folders,
//! by which commands, and what was shipped.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::did::stages;
use crate::labels;

use super::landed::Landed;
use super::steps::{End, Span};
use super::{top, Named, Num};

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Code {
    /// The endings of the files changed, by how often.
    pub languages: Vec<Named>,
    /// The programs run.
    pub commands: Vec<Named>,
    /// The files changed the most often.
    pub files: Vec<Named>,
    /// The folders.
    pub folders: Vec<Named>,
    /// The products and branches, by their messages.
    pub branches: Vec<Named>,
    /// The command line run the most often; none when none ran twice.
    pub repeated: Option<Named>,
    /// What landed, by repository.
    pub landed: Vec<Landed>,
}

/// Stands for the branch of a reply that names none.
const NO_BRANCH: &str = "no branch";

/// The section of `span`; `landed` is what landed in it.
#[must_use]
pub fn code(span: &Span<'_, '_>, landed: Vec<Landed>) -> Code {
    let lists = span.work.params.lists;
    let mut files: BTreeMap<&str, u64> = BTreeMap::new();
    let mut commands: BTreeMap<&str, u64> = BTreeMap::new();
    for step in &span.steps {
        for file in step.change.iter().flat_map(|change| &change.files) {
            *files.entry(file).or_default() += 1;
        }
        for label in step.labels() {
            *commands.entry(label).or_default() += 1;
        }
    }
    Code {
        languages: top(by(&files, ending), lists.short),
        folders: by_folder(&files, lists.short),
        files: named_files(files, lists.long),
        commands: top(commands, lists.long),
        branches: top(branches(span), lists.short),
        repeated: repeated(span),
        landed,
    }
}

/// The counts of `files` by a part of each path.
fn by<'a>(
    files: &BTreeMap<&'a str, u64>,
    part: impl Fn(&'a str) -> Option<String>,
) -> BTreeMap<String, u64> {
    let mut parts = BTreeMap::new();
    for (file, n) in files {
        if let Some(part) = part(file) {
            *parts.entry(part).or_default() += n;
        }
    }
    parts
}

fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The ending of a file's name; none for one without, as `.gitignore`.
fn ending(path: &str) -> Option<String> {
    let (name, ending) = last_part(path).rsplit_once('.')?;
    let is_one = !name.is_empty()
        && (1..=10).contains(&ending.len())
        && ending.chars().all(|c| c.is_ascii_alphanumeric());
    is_one.then(|| ending.to_ascii_lowercase())
}

/// The folders of `files`, each by its last two names.
fn by_folder(files: &BTreeMap<&str, u64>, most: usize) -> Vec<Named> {
    let folder = |path: &str| Some(path.rsplit_once('/')?.0.to_string());
    let mut folders = top(by(files, folder), most);
    for folder in &mut folders {
        let mut names = folder.whole.rsplit('/');
        let last = names.next().unwrap_or("");
        folder.name = names
            .next()
            .map_or_else(|| last.to_string(), |above| format!("{above}/{last}"));
    }
    folders
}

fn named_files(files: BTreeMap<&str, u64>, most: usize) -> Vec<Named> {
    let mut named = top(files, most);
    for file in &mut named {
        file.name = last_part(&file.whole).to_string();
    }
    named
}

/// The messages of each product and branch, by the last reply of a session.
fn branches(span: &Span<'_, '_>) -> BTreeMap<String, u64> {
    let mut branches: BTreeMap<String, u64> = BTreeMap::new();
    for (_, seen, n) in span.messages() {
        let last = span.work.last_own(seen);
        let product = last.map_or_else(
            || labels::NO_PRODUCT.to_string(),
            |last| labels::product(&last.place),
        );
        let branch = last.and_then(|last| last.reply.piece.branch.as_deref());
        let name = format!("{product} · {}", branch.unwrap_or(NO_BRANCH));
        *branches.entry(name).or_default() += n;
    }
    branches
}

/// The command line that ran the most often, when one ran more than once.
fn repeated(span: &Span<'_, '_>) -> Option<Named> {
    let mut times: BTreeMap<u64, (u64, &str)> = BTreeMap::new();
    for step in span.steps.iter().filter(|step| step.end != End::Refused) {
        let asked = step.called.asked;
        let shell = asked
            .did
            .shell
            .as_ref()
            .filter(|shell| !shell.labels.is_empty());
        if let (Some(shell), Some(command)) = (shell, asked.command.as_deref()) {
            times.entry(shell.same).or_insert((0, command)).0 += 1;
        }
    }
    let (n, command) = times.into_values().max_by_key(|(n, _)| *n)?;
    let whole = stages::said(command);
    (n > 1).then(|| Named {
        name: whole
            .chars()
            .take(span.work.params.lists.line_chars)
            .collect(),
        whole,
        n: Num(n),
    })
}
