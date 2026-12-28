//! What a command writes: the text fed into a file, where output goes,
//! programs that edit or copy, and scripts that write.

use crate::facts::Text;

use super::edits::lines_of;
use super::looked::{edits_in_place, handed};
use super::stages::{label, Stage};
use super::words::{written_file, written_into};

/// Programs whose argument is a file they change.
const CHANGE: [&str; 5] = ["cp", "mv", "install", "touch", "tee"];
/// Of those, the ones that change the last file named.
const CHANGE_THE_LAST: [&str; 3] = ["cp", "mv", "install"];
/// Programs that take a script as the text they are fed.
const RUN_A_SCRIPT: [&str; 5] = ["python3", "python", "perl", "node", "ruby"];
/// What a script holds that writes a file.
const SCRIPT_WRITES: [&str; 8] = [
    "write_text(",
    "write_bytes(",
    "writeFileSync(",
    "appendFileSync(",
    ".write(",
    ", 'w'",
    ", \"w\"",
    ", 'a'",
];
/// What stands before the file's name in a script.
const SCRIPT_NAMES: [&str; 4] = ["Path(", "open(", "writeFileSync(", "appendFileSync("];
/// Commands that change files they do not name.
const CHANGE_UNNAMED: [&str; 2] = ["git apply", "patch"];

/// Something a command writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The file; none when the command does not name it.
    pub file: Option<Text>,
    /// The lines put into it, when their text is on the line.
    pub added: Option<u64>,
    /// Whether it is written from its first line to its last, and not changed
    /// where it lies or added to.
    pub is_whole: bool,
}

/// What `stages` write, each file once: one that is written whole anywhere is
/// whole, and its lines add up. None when they write nothing.
#[must_use]
pub fn writes(stages: &[Stage]) -> Option<Vec<Written>> {
    let mut files: Vec<Written> = Vec::new();
    for written in stages.iter().flat_map(of_stage) {
        let held = files.iter_mut().find(|held| held.file == written.file);
        let Some(held) = held else {
            files.push(written);
            continue;
        };
        held.is_whole |= written.is_whole;
        held.added = match (held.added, written.added) {
            (Some(one), Some(more)) => Some(one.saturating_add(more)),
            (one, more) => one.or(more),
        };
    }
    (!files.is_empty()).then_some(files)
}

/// What one stage writes.
fn of_stage(stage: &Stage) -> Vec<Written> {
    let folder = stage.folder.as_deref();
    let into = written_into(&stage.raw, folder);
    let mut all = match &stage.body {
        Some(body) => fed(stage, body, &into),
        None => Vec::new(),
    };
    all.extend(into.into_iter().map(|(file, _)| changed(Some(file))));
    all.extend(by_its_program(stage));
    all
}

/// A file that is changed, and of which no more is known.
fn changed(file: Option<String>) -> Written {
    Written {
        file: file.map(Text::from),
        added: None,
        is_whole: false,
    }
}

/// Each of `files`; one unnamed when there is none.
fn each_changed(files: Vec<String>) -> Vec<Written> {
    if files.is_empty() {
        return vec![changed(None)];
    }
    files.into_iter().map(|file| changed(Some(file))).collect()
}

/// What a stage does with the text it is fed: `cat > file` and `tee file` put
/// it into a file, and a script may write.
fn fed(stage: &Stage, body: &str, into: &[(String, bool)]) -> Vec<Written> {
    let folder = stage.folder.as_deref();
    let files: Vec<(String, bool)> = match stage.label.as_str() {
        "cat" => into.to_vec(),
        "tee" => {
            let adds = stage.has("-a") || stage.has("--append");
            let named = stage.text.split_whitespace().skip(1);
            let files = named.filter_map(|word| written_file(word, folder));
            files.map(|file| (file, adds)).collect()
        }
        program => {
            let is_script = RUN_A_SCRIPT.contains(&program) && stage.has("-");
            let writes = is_script && SCRIPT_WRITES.iter().any(|sign| body.contains(sign));
            let named = || each_changed(named_in_script(body, folder));
            return if writes { named() } else { Vec::new() };
        }
    };
    let added = Some(lines_of(body.trim_end_matches('\n')));
    let written = files.into_iter().map(|(file, adds)| Written {
        file: Some(file.into()),
        added,
        is_whole: !adds,
    });
    written.collect()
}

/// The files a script names where it opens them.
fn named_in_script(body: &str, folder: Option<&str>) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for opener in SCRIPT_NAMES {
        for after in body.split(opener).skip(1) {
            let quote = after.chars().next().filter(|c| ['\'', '"'].contains(c));
            let name = quote.and_then(|quote| after.split(quote).nth(1));
            let file = name.and_then(|name| written_file(name, folder));
            files.extend(file.filter(|file| !files.contains(file)));
        }
    }
    files
}

/// What a stage changes by the program it runs.
fn by_its_program(stage: &Stage) -> Vec<Written> {
    let (program, folder) = (stage.label.as_str(), stage.folder.as_deref());
    let words = || stage.text.split_whitespace().skip(1);
    let file = |word| written_file(word, folder);
    if edits_in_place(program, &stage.text) || CHANGE_THE_LAST.contains(&program) {
        let named: Vec<String> = words().filter_map(file).collect();
        return each_changed(named.into_iter().next_back().into_iter().collect());
    }
    if CHANGE.contains(&program) {
        // The text `tee` is fed was read with it.
        let named = words().filter_map(file).collect();
        return if stage.body.is_some() {
            Vec::new()
        } else {
            each_changed(named)
        };
    }
    let hands_over = handed(program, &stage.text).is_some_and(|inner| {
        label(&inner)
            .is_some_and(|run| edits_in_place(&run, &inner) || CHANGE.contains(&run.as_str()))
    });
    if hands_over || CHANGE_UNNAMED.contains(&program) {
        return vec![changed(None)];
    }
    Vec::new()
}
