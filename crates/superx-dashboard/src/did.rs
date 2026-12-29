//! What a call did, read once when its line is read: what it wrote, what it
//! looked at and what it shipped. What needs the call alone is read from the
//! call, what needs its answer alone from the answer, so that the two may come
//! in either order; the page puts them together.
//!
//! The files of this folder were written on 2026-12-28 from
//! `crates/superx-mod-ui/src/stats.rs` at 4dbd49c9: [`stages`] and [`words`]
//! from its splitting of a command line, [`looked`] from `shell_inspects` and
//! `inspected_paths`, [`wrote`] from `shell_write`, [`shipped`] from
//! `shipping`, `shipped` and `shipping_detail`, [`edits`] from `block_lines`,
//! `replaced_lines` and `recorded_diff`.

use crate::facts::Text;

pub mod edits;
pub mod looked;
pub mod shipped;
pub mod stages;
pub mod words;
pub mod wrote;

pub use edits::Edit;
pub use shipped::{Printed, Ship};
pub use wrote::Written;

/// What a call says it does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Did {
    /// What it puts into a file and takes out; none when its own words do not
    /// say.
    pub edit: Option<Edit>,
    /// The texts it puts in and takes out, as marks that tell them apart.
    pub texts: Texts,
    /// What its command does; none for a call that runs none.
    pub shell: Option<Box<Shell>>,
}

/// The text a call puts into a file and the one it takes out, each as a mark
/// that is the same for the same text; none for a text too short to know again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Texts {
    /// Put in.
    pub put: Option<u64>,
    /// Taken out.
    pub out: Option<u64>,
}

/// What a command line does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shell {
    /// The programs it runs, each with its verb: `git commit`.
    pub labels: Vec<Text>,
    /// The same for every command line that runs the same.
    pub same: u64,
    /// Whether it tests or builds.
    pub verifies: bool,
    /// Whether every stage of it only looks.
    pub only_looks: bool,
    /// The files it changes; none when it changes nothing.
    pub writes: Option<Vec<Written>>,
    /// The files it looks at.
    pub looks_at: Vec<Text>,
    /// What it means to ship, in its order.
    pub ships: Vec<Ship>,
    /// How often it asks git for the long form of the status, which says
    /// "nothing to commit" of a clean tree.
    pub statuses: usize,
}

impl Shell {
    /// What `command` does, run in `folder`.
    #[must_use]
    pub fn of(command: &str, folder: Option<&str>) -> Self {
        let stages = stages::stages(command, folder);
        let own = stages.iter().filter(|stage| !stage.is_noise());
        Self {
            labels: own.map(|stage| stage.label.as_str().into()).collect(),
            same: stages::same(&stages),
            verifies: stages.iter().any(stages::Stage::verifies),
            only_looks: looked::only_looks(&stages),
            writes: wrote::writes(&stages),
            looks_at: looked::files(&stages),
            ships: shipped::ships(&stages),
            statuses: shipped::long_statuses(&stages),
        }
    }
}

#[cfg(test)]
#[path = "tests/did.rs"]
mod tests;
