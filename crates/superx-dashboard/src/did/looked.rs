//! What a command only looks at.

use crate::facts::Text;

use super::stages::{label, Stage};
use super::words;

/// Programs that look and change nothing.
const LOOK: [&str; 22] = [
    "cat", "head", "tail", "less", "more", "sed", "awk", "grep", "egrep", "fgrep", "rg", "ag",
    "find", "fd", "ls", "tree", "wc", "stat", "file", "jq", "yq", "diff",
];
/// The verbs of git and gh that only look.
const VERBS: [&str; 15] = [
    "git log",
    "git status",
    "git diff",
    "git show",
    "git blame",
    "git rev-parse",
    "git ls-files",
    "git describe",
    "git shortlog",
    "gh pr view",
    "gh pr list",
    "gh pr diff",
    "gh pr checks",
    "gh issue view",
    "gh issue list",
];
/// Programs whose first word is a pattern or a script, not a file.
const PATTERN_FIRST: [&str; 8] = ["grep", "egrep", "fgrep", "rg", "ag", "sed", "awk", "jq"];
/// The switches of xargs whose next word is their value.
const XARGS_VALUED: [&str; 8] = ["-n", "-I", "-L", "-P", "-s", "-d", "-E", "-a"];
/// The switches of find that run a program on what it finds.
const FIND_RUNS: [&str; 4] = ["-exec", "-execdir", "-ok", "-okdir"];
/// Characters of a pattern, which the paths these agents read never hold.
const NOT_IN_A_PATH: [char; 12] = ['*', '?', '^', '$', '|', '\\', '[', ']', '{', '}', '`', '\n'];

/// Whether every stage but noise only looks, and one does.
#[must_use]
pub fn only_looks(stages: &[Stage]) -> bool {
    let mut real = stages.iter().filter(|stage| !stage.is_noise()).peekable();
    real.peek().is_some() && real.all(|stage| looks(&stage.label, &stage.text))
}

/// Whether a stage only looks: `sed -i` writes, and so does what `find -exec`
/// may run.
fn looks(label: &str, text: &str) -> bool {
    if label.starts_with("gh ") {
        // The verb of gh is two words.
        let words: Vec<&str> = text.split_whitespace().take(3).collect();
        return VERBS.contains(&words.join(" ").as_str());
    }
    if VERBS.contains(&label) {
        return true;
    }
    if !LOOK.contains(&label) || edits_in_place(label, text) {
        return false;
    }
    if label != "find" {
        return true;
    }
    let deletes = text.split_whitespace().any(|word| word == "-delete");
    // What find runs is no find again: one step, whatever the line holds.
    let runs_a_look = handed(label, text).is_none_or(|inner| {
        self::label(&inner).is_some_and(|run| {
            run != "find" && LOOK.contains(&run.as_str()) && !edits_in_place(&run, &inner)
        })
    });
    !deletes && runs_a_look
}

/// Whether a stage changes a file where it lies: `sed -i`, `awk -i inplace`,
/// `perl -pi`.
#[must_use]
pub fn edits_in_place(label: &str, text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().skip(1).collect();
    let pair = |pair: &[&str]| pair == ["-i", "inplace"];
    match label {
        "sed" => words
            .iter()
            .any(|word| carries_i(word, "efl") || word.starts_with("--in-place")),
        "awk" => words.windows(2).any(pair) || words.contains(&"--inplace"),
        "perl" => words.iter().any(|word| carries_i(word, "MmIeExdDC")),
        _ => false,
    }
}

/// Whether a group of one-letter switches holds `i`: `-pi.bak`. Reading stops
/// at the first of `valued`, which takes the rest of the word as its value:
/// `-MList::Util` loads a module.
fn carries_i(word: &str, valued: &str) -> bool {
    let switches = word.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
    let first = |c: char| c == 'i' || valued.contains(c);
    switches.and_then(|switches| switches.chars().find(|c| first(*c))) == Some('i')
}

/// The command that `find -exec` or `xargs` runs on the files it is handed.
#[must_use]
pub fn handed(label: &str, text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let mut inner = Vec::new();
    match label {
        "find" => {
            words.find(|word| FIND_RUNS.contains(word))?;
        }
        "xargs" => {
            words.find(|word| word.rsplit('/').next() == Some("xargs"))?;
            let mut is_value = false;
            let first = words.find(|word| {
                let was_value = std::mem::replace(&mut is_value, XARGS_VALUED.contains(word));
                !was_value && !word.starts_with('-')
            });
            inner.extend(first);
        }
        _ => return None,
    }
    let ends = |word: &&str| [";", "\\;", "';'", "+"].contains(word);
    inner.extend(words.take_while(|word| !ends(word)));
    (!inner.is_empty()).then(|| inner.join(" "))
}

/// The files the stages that look read into the call's answer, each once, in
/// their order. Only what has the shape of a path: with a slash, no address
/// and no pattern.
#[must_use]
pub fn files(stages: &[Stage]) -> Vec<Text> {
    let mut files: Vec<Text> = Vec::new();
    for stage in stages {
        let is_look = !stage.is_noise() && looks(&stage.label, &stage.text);
        if !is_look || words::sends_its_output_away(&stage.raw) {
            continue;
        }
        for word in operands(stage) {
            let word = word.trim_matches([',', ';', '(', ')']);
            let is_path =
                word.contains('/') && !word.contains("://") && !word.contains(NOT_IN_A_PATH);
            let file = is_path.then(|| words::placed(word, stage.folder.as_deref()));
            let file = file.flatten().map(Text::from);
            files.extend(file.filter(|file| !files.contains(file)));
        }
    }
    files
}

/// What a stage's program is given that is no switch and no pattern. git and
/// gh take names of commits, so theirs is what stands after `--`.
fn operands(stage: &Stage) -> Vec<String> {
    let label = stage.label.as_str();
    let given = words::arguments(&stage.raw);
    if label.starts_with("git ") || label.starts_with("gh ") {
        let after = given.into_iter().skip_while(|word| word != "--");
        return after.skip(1).collect();
    }
    let is_pattern_first = PATTERN_FIRST.contains(&label);
    let named = |word: &String| word.starts_with('-') && switch(label, word).names_the_pattern;
    let mut is_pattern = is_pattern_first && !given.iter().any(named);
    let mut values = 0_usize;
    let files = given.into_iter().filter(|word| {
        if values > 0 {
            values -= 1;
            return false;
        }
        if word.starts_with('-') && word.len() > 1 {
            values = if is_pattern_first {
                switch(label, word).values
            } else {
                0
            };
            return false;
        }
        !std::mem::take(&mut is_pattern)
    });
    files.collect()
}

/// What a switch of a program that takes its pattern first stands for.
#[derive(Default)]
struct Switch {
    /// How many words after it are its value.
    values: usize,
    /// Whether it says the pattern, so that every operand is a file.
    names_the_pattern: bool,
}

/// `switch` of the program `label`: `awk -v` takes a value, `grep -v` none.
fn switch(label: &str, switch: &str) -> Switch {
    const PATTERNS: [&str; 6] = [
        "-e",
        "--regexp",
        "--expression",
        "-f",
        "--file",
        "--from-file",
    ];
    if PATTERNS.contains(&switch) {
        return Switch {
            values: 1,
            names_the_pattern: true,
        };
    }
    let search = [
        "-A",
        "-B",
        "-C",
        "-m",
        "--max-count",
        "--context",
        "--after-context",
        "--before-context",
    ];
    let own: &[&str] = match label {
        "grep" | "egrep" | "fgrep" => &["-d", "-D", "--include", "--exclude", "--exclude-dir"],
        "rg" => &[
            "-g",
            "--glob",
            "--iglob",
            "-t",
            "--type",
            "-T",
            "--type-not",
            "-j",
            "-M",
            "-d",
            "--max-depth",
        ],
        "ag" => &["-G", "-g", "--ignore", "--depth"],
        "awk" => &["-F", "-v"],
        "sed" => &["-l"],
        "jq" if ["--arg", "--argjson", "--slurpfile", "--rawfile"].contains(&switch) => {
            return Switch {
                values: 2,
                names_the_pattern: false,
            };
        }
        "jq" => &["--indent"],
        _ => &[],
    };
    let searches = !["sed", "awk", "jq"].contains(&label);
    let is_valued = own.contains(&switch) || (searches && search.contains(&switch));
    let attached = ["--regexp=", "--expression=", "--file=", "--from-file="];
    let lists_files = label == "rg" && switch == "--files";
    Switch {
        values: usize::from(is_valued),
        names_the_pattern: lists_files || attached.iter().any(|form| switch.starts_with(form)),
    }
}
