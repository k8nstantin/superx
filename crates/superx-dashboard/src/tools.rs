//! What a tool does, and which files are the work.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::product::Kept;
use crate::work::Work;

/// Which tools write, which read and which run a command, by their own names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tools {
    /// Those that write a file.
    pub write: Vec<String>,
    /// Those that read.
    pub read: Vec<String>,
    /// Those that run a command.
    pub shell: Vec<String>,
    /// Those that hand work to a helper agent.
    pub helper: Vec<String>,
    /// Those that ask the web.
    pub web: Vec<String>,
}

/// What a tool does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// It writes a file.
    Write,
    /// It reads.
    Read,
    /// It runs a command.
    Shell,
    /// Anything else.
    Other,
}

impl Tools {
    /// Whether the tool of this name hands work to a helper agent.
    #[must_use]
    pub fn is_helper(&self, tool: &str) -> bool {
        self.helper.iter().any(|name| name == tool)
    }

    /// Whether the tool of this name asks the web.
    #[must_use]
    pub fn is_web(&self, tool: &str) -> bool {
        self.web.iter().any(|name| name == tool)
    }

    /// What the tool of this name does.
    #[must_use]
    pub fn does(&self, tool: &str) -> Does {
        let is_in = |names: &[String]| names.iter().any(|name| name == tool);
        if is_in(&self.write) {
            Does::Write
        } else if is_in(&self.read) {
            Does::Read
        } else if is_in(&self.shell) {
            Does::Shell
        } else {
            Does::Other
        }
    }
}

/// Where an agent keeps what is not the work: its notes, logs and own state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scratch {
    /// How such a path begins.
    pub begins: Vec<String>,
    /// What such a path holds.
    pub holds: Vec<String>,
}

impl Scratch {
    /// Whether every text finds only some paths, and not every one.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let mut all = self.begins.iter().chain(&self.holds);
        !all.any(String::is_empty)
    }

    /// Whether `path` is in such a place.
    #[must_use]
    pub fn has(&self, path: &str) -> bool {
        self.begins.iter().any(|begins| path.starts_with(begins))
            || self.holds.iter().any(|holds| path.contains(holds))
    }
}

/// Whether a file is of the work: in a repository the agents work in, scratch
/// folder or not, since a worktree may stand in one; or not in a scratch
/// folder.
#[must_use]
pub fn is_work(path: &str, work: &Work<'_>) -> bool {
    let is_kept = |folder: &Path| {
        let folder = folder.to_str()?;
        let (_, kept) = work.outside.products.of(folder, work.params)?;
        Some(kept == Kept::Here)
    };
    !work.params.scratch.has(path)
        || Path::new(path)
            .ancestors()
            .any(|folder| is_kept(folder) == Some(true))
}
