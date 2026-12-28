//! What is looked for in the text of an answer: whether a gate passed, and
//! whether a credential stands in it.

use serde::{Deserialize, Serialize};

use crate::did::Shell;
use crate::facts::Text;
use crate::params::Refusal;
use crate::patterns::Patterns;

/// A check a pull request is opened behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// Its name.
    pub name: String,
    /// The program that runs it, with its verb: `cargo test`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What the command that runs it holds, where no program names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<String>,
    /// What its answer holds when it passed.
    pub passes: String,
    /// What its answer holds when it did not, whatever else it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fails: Option<String>,
}

impl Gate {
    /// Whether it can be told from other commands and other answers.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let known_by = self.label.iter().chain(&self.holds);
        let texts = [&self.name, &self.passes];
        let mut texts = texts.into_iter().chain(known_by).chain(&self.fails);
        (self.label.is_some() || self.holds.is_some()) && !texts.any(String::is_empty)
    }

    /// Whether `command`, which does what `shell` says, runs it.
    #[must_use]
    pub fn is_run_by(&self, shell: &Shell, command: &str) -> bool {
        let is_label = |label: &String| shell.labels.iter().any(|own| **own == **label);
        self.label.as_ref().is_some_and(is_label)
            || self
                .holds
                .as_ref()
                .is_some_and(|holds| command.contains(holds))
    }

    fn is_passed(&self, answer: &str) -> bool {
        let failed = self
            .fails
            .as_ref()
            .is_some_and(|fails| answer.contains(fails));
        !failed && answer.contains(&self.passes)
    }
}

/// Everything that is looked for.
#[derive(Debug, Clone, Default)]
pub struct Signs {
    /// The gates.
    pub gates: Vec<Gate>,
    /// How a credential looks.
    pub secrets: Patterns,
    /// How a refused call is known.
    pub refusals: Vec<Refusal>,
}

/// What an answer tells beside its length, its tests and what it shipped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heard {
    /// How many bytes of text it put into the context.
    pub bytes: u64,
    /// How many errors of a compiler it names.
    pub compile_errors: u64,
    /// Whether a credential stands in it.
    pub has_secret: bool,
    /// Whether the call made a new file.
    pub is_new_file: bool,
    /// The gates whose words for having passed it holds.
    pub gates: Vec<Text>,
    /// The kind of refusal the agent notes with it.
    pub denied: Option<Text>,
}

/// How the lines of a compiler's errors begin.
const ERROR_BEGINS: [&str; 2] = ["error[", "error: could not compile"];
/// What a line of the TypeScript compiler's errors holds.
const ERROR_HOLDS: &str = " error TS";

impl Heard {
    /// What `text` tells.
    #[must_use]
    pub fn of(text: &str, signs: &Signs) -> Self {
        let is_error = |line: &&str| {
            let line = line.trim_start();
            ERROR_BEGINS.iter().any(|begins| line.starts_with(begins)) || line.contains(ERROR_HOLDS)
        };
        let passed = signs.gates.iter().filter(|gate| gate.is_passed(text));
        Self {
            bytes: crate::len64(text.len()),
            compile_errors: crate::len64(text.lines().filter(is_error).count()),
            has_secret: signs.secrets.find(text),
            is_new_file: false,
            gates: passed.map(|gate| gate.name.as_str().into()).collect(),
            denied: None,
        }
    }
}

#[cfg(test)]
#[path = "tests/signs.rs"]
mod tests;
