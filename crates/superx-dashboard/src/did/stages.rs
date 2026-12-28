//! A command line into its stages, each with the program it runs, the folder
//! it runs in and the text it is fed.

use super::words;

/// Words of the shell and of scripts that are no program.
const NOT_A_PROGRAM: [&str; 22] = [
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "let", "local", "return", "break", "continue", "assert", "print", "import", "def", "class",
];
/// What stands before a program: grouping, and programs that run another.
const WRAPPERS: [&str; 8] = ["(", ")", "{", "}", "sudo", "time", "env", "nohup"];
/// Programs that only move the shell or set it up.
const MOVES: [&str; 6] = ["cd", "pushd", "popd", "export", "source", "."];
/// Programs whose first word says what they do.
const WITH_A_VERB: [&str; 9] = [
    "git", "cargo", "npm", "npx", "docker", "go", "gh", "pnpm", "yarn",
];
/// Switches whose next word is their value: `git -C dir status`.
const VALUED: [&str; 6] = ["-C", "-c", "--git-dir", "--work-tree", "-f", "--file"];
/// Programs that say nothing about the work.
const NOISE: [&str; 8] = [
    "echo", "printf", "true", "false", "pwd", "env", "which", "type",
];

/// One program of a command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The program, with its verb where it has one: `git commit`.
    pub label: String,
    /// Its words, without where its input and output go.
    pub text: String,
    /// As written.
    pub raw: String,
    /// The folder it runs in; none when the line does not say it.
    pub folder: Option<String>,
    /// The text it is fed on the line itself.
    pub body: Option<String>,
}

impl Stage {
    /// Whether it says nothing about the work.
    #[must_use]
    pub fn is_noise(&self) -> bool {
        NOISE.contains(&self.label.as_str())
    }

    /// Whether it tests or builds.
    #[must_use]
    pub fn verifies(&self) -> bool {
        is_test(&self.label) || is_build(&self.label)
    }

    /// Whether one of its words is `word`.
    #[must_use]
    pub fn has(&self, word: &str) -> bool {
        self.text.split_whitespace().any(|own| own == word)
    }
}

/// The same number for the same programs with the same words, fed the same
/// text; what says nothing about the work does not count.
#[must_use]
pub fn same(stages: &[Stage]) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    for stage in stages.iter().filter(|stage| !stage.is_noise()) {
        (&stage.text, &stage.body).hash(&mut hasher);
    }
    hasher.finish()
}

/// `command` in one line, without what says nothing about the work and where
/// its output goes.
#[must_use]
pub fn said(command: &str) -> String {
    let stages = stages(command, None);
    let own = stages.iter().filter(|stage| !stage.is_noise());
    let words = own.map(|stage| stage.text.split_whitespace().collect::<Vec<_>>().join(" "));
    words.collect::<Vec<_>>().join(" && ")
}

/// Whether the program of this label tests.
#[must_use]
pub fn is_test(label: &str) -> bool {
    label.contains("test") || label.starts_with("jest")
}

/// Whether the program of this label builds.
#[must_use]
pub fn is_build(label: &str) -> bool {
    ["build", "compile"].iter().any(|word| label.contains(word))
        || label.starts_with("tsc")
        || label == "cargo check"
        || label == "make"
}

/// The stages of `command`, run in `folder`, but for those that only move the
/// shell. A `cd` moves every stage after it; one inside `( … )` only the rest
/// of its subshell.
#[must_use]
pub fn stages(command: &str, folder: Option<&str>) -> Vec<Stage> {
    let (line, bodies) = parted(command);
    let mut bodies = bodies.into_iter();
    let mut here = folder.map(str::to_string);
    let mut outer: Vec<Option<String>> = Vec::new();
    let mut all = Vec::new();
    for raw in split(&line) {
        let trimmed = raw.trim();
        for _ in trimmed.chars().take_while(|c| *c == '(') {
            outer.push(here.clone());
        }
        let closes = trimmed.chars().rev().take_while(|c| *c == ')').count();
        let body = delimiter(&raw).and_then(|_| bodies.next());
        let text = words::without_redirections(&raw);
        if let Some(moved) = words::moved(&raw, here.as_deref()) {
            here = moved;
        } else if let Some(label) = label(&text) {
            all.push(Stage {
                label,
                text,
                raw,
                folder: here.clone(),
                body,
            });
        }
        for _ in 0..closes {
            here = outer.pop().unwrap_or(here);
        }
    }
    all
}

/// `line` parted where the shell parts it: at `|`, `;`, `&&` and the end of a
/// line, never inside quotes. A lone `&` parts nothing: `2>&1` holds one.
fn split(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let ends = quote.is_none()
            && match c {
                '|' | ';' | '\n' | '\r' => true,
                '&' => chars.next_if_eq(&'&').is_some(),
                _ => false,
            };
        if ends {
            parts.push(std::mem::take(&mut part));
            continue;
        }
        quote = match quote {
            None if c == '\'' || c == '"' => Some(c),
            Some(open) if open == c => None,
            still => still,
        };
        part.push(c);
    }
    parts.push(part);
    parts
}

/// The word that ends the text a line feeds a program: `<<EOF`, `<<'EOF'`.
fn delimiter(line: &str) -> Option<&str> {
    let (_, after) = line.split_once("<<")?;
    let word = after.trim_start_matches('-').split_whitespace().next()?;
    let word = word.trim_matches(['\'', '"']);
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!word.is_empty() && word.chars().all(is_word)).then_some(word)
}

/// A command without the texts it feeds its programs, and those texts in
/// their order: they are data, not commands.
fn parted(command: &str) -> (String, Vec<String>) {
    let mut line_alone = String::with_capacity(command.len());
    let mut bodies = Vec::new();
    let mut lines = command.lines();
    while let Some(line) = lines.next() {
        line_alone.push_str(line);
        line_alone.push('\n');
        let Some(end) = delimiter(line) else {
            continue;
        };
        let body = lines.by_ref().take_while(|line| line.trim() != end);
        let mut text = String::new();
        for line in body {
            text.push_str(line);
            text.push('\n');
        }
        bodies.push(text);
    }
    (line_alone, bodies)
}

/// The program a stage runs, with its verb where it has one; none for a stage
/// that only moves the shell, for its grammar and for an empty one.
#[must_use]
pub fn label(stage: &str) -> Option<String> {
    let mut words = words::bare(stage).skip_while(|word| is_before_a_program(word));
    let path = words.next()?;
    let program = path.rsplit('/').next().unwrap_or(path);
    let begins = |c: char| c.is_ascii_alphabetic() || c == '_';
    if !program.starts_with(begins) || MOVES.contains(&program) || NOT_A_PROGRAM.contains(&program)
    {
        return None;
    }
    if !WITH_A_VERB.contains(&program) {
        return Some(program.to_string());
    }
    Some(match verb(&mut words) {
        Some(verb) => format!("{program} {verb}"),
        None => program.to_string(),
    })
}

/// Whether a word stands before a program: a setting, or one of the wrappers.
pub(super) fn is_before_a_program(word: &str) -> bool {
    word.contains('=') || WRAPPERS.contains(&word)
}

/// The first of `words` that is no switch, no value of one and no path; of
/// `run`, with the script it runs.
fn verb<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<String> {
    let mut is_value = false;
    while let Some(word) = words.next() {
        if std::mem::take(&mut is_value) {
            continue;
        }
        is_value = VALUED.contains(&word);
        if word.starts_with('-') || word.contains('/') || word.starts_with('.') {
            continue;
        }
        let script = (word == "run")
            .then(|| words.find(|word| !word.starts_with('-')))
            .flatten();
        return Some(script.map_or_else(|| word.to_string(), |script| format!("run {script}")));
    }
    None
}
