//! The SuperX dashboard (#631): its own executable, `superx-dashboard`, on the
//! kernel `superx-jeffe`. It shows what the agents are doing, what it uses,
//! what came of it, and whether everything is captured. It is linked into
//! nothing and changes nothing of what it reads.
//!
//! The command line, start and stop, the lock and the reading of the instance
//! ([`daemon`], [`instance`], `main.rs`) and the frame of the process
//! ([`serve`]) were written on 2026-12-26 from `crates/superx-claude-code` at
//! 709e8067.
//!
//! From the database to a page:
//!
//! - [`read`] is one pass over the captured lines, [`cursor`] where the next
//!   begins, [`batches`] which rows it asks for together, [`left`] those it
//!   asks for again, [`first`] how far a start has read, [`names`] whose a
//!   line is; [`held`] is what the loops
//!   share; [`instead`] gives a row without a text one; [`claude`] and [`antigravity`] turn a line into [`facts`], each
//!   the only file that knows its agent's fields, [`counts`] finds the tests a
//!   text reports, [`did`] what a call changes, looks at and ships;
//! - what is not in the lines: [`product`] which product and task a line is
//!   of, [`git`] what a main line holds, [`landings`] what that says, [`hub`]
//!   pull requests and issues, [`adapters`] how the adapters stand;
//!   [`commands`] is the one way out to other programs, [`known`] what each
//!   source said last and [`outside`] all of it;
//! - [`work`] joins the two: every reply with its product, its task, its time
//!   and what its tokens are in one size, at one moment; [`sums`] adds
//!   replies up; [`size`] is the size of each model's token;
//!   [`ground`] is what landed of a product and its pull requests; [`tasks`]
//!   its tasks and [`stage`] where each stands; [`say`] writes a number as
//!   the pages show it and [`labels`] what a model, a task and a session are
//!   called;
//! - [`front`] is the answer of the page Status, [`range`] the spans it can
//!   be asked for; [`sessions`] is the answer of the page Sessions; [`today`] is the answer of the page Today, a file for each of its
//!   sections, [`days`] the measures of a day, [`board`] what the approved
//!   pages fix;
//! - [`params`] the parameters, [`waits`] every wait, [`time`] the clock on
//!   the wall, [`models`] the table of models, [`states`] whether a session
//!   runs, [`tools`] what a tool does and which files are the work.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

pub mod adapters;
pub mod answers;
pub mod antigravity;
pub mod bands;
pub mod batches;
pub mod board;
pub mod change;
pub mod claude;
pub mod commands;
pub mod counts;
pub mod cursor;
pub mod daemon;
pub mod days;
pub mod desk;
pub mod did;
pub mod doors;
pub mod export;
pub mod facts;
pub mod find;
pub mod first;
pub mod front;
pub mod git;
pub mod ground;
pub mod held;
pub mod http;
pub mod hub;
pub mod instance;
pub mod instead;
pub mod known;
pub mod labels;
pub mod landings;
pub mod left;
pub mod looks;
#[cfg(test)]
#[path = "tests/made.rs"]
pub(crate) mod made;
pub mod marks;
pub mod models;
pub mod names;
pub mod outside;
pub mod params;
pub mod patterns;
pub mod places;
pub mod product;
pub mod range;
pub mod read;
pub(crate) mod refused;
pub mod rows;
pub mod say;
pub mod serve;
pub mod session;
pub mod sessions;
pub mod settings;
pub mod shown;
pub(crate) mod shown_antigravity;
pub(crate) mod shown_claude;
pub mod signs;
pub mod size;
pub mod stage;
pub mod standing;
pub mod start;
pub mod states;
pub mod stats;
pub mod status;
pub mod sums;
pub mod system;
pub mod talk;
pub mod tasks;
pub mod time;
pub mod today;
pub mod tools;
pub mod waits;
pub mod who;
pub mod work;

use superx_jeffe::{Failure, KernelError, Outcome};

/// The module's name in the registry, the name of its folder in the instance,
/// and the target of its log lines.
pub const MODULE_NAME: &str = "dashboard";

/// The executable's name, as the system reports a running one.
pub const EXE_NAME: &str = "superx-dashboard";

/// The lock file's name: the system lets only one of them run on an
/// instance.
pub const LOCK_FILE: &str = "superx-dashboard.lock";

/// What went wrong. Each kind is a value; none is matched by its text.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A call of the kernel failed; it says which, on what and why.
    #[error(transparent)]
    Kernel(#[from] KernelError),
    /// A file or folder could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// Why it could not.
        source: std::io::Error,
    },
    /// A file of the instance is not the JSON it should be.
    #[error("{}: {source}", path.display())]
    NotJson {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        source: serde_json::Error,
    },
    /// Something ran past its limit.
    #[error("{what} took longer than {limit_ms} ms")]
    TimedOut {
        /// What was being done.
        what: &'static str,
        /// The limit it ran past.
        limit_ms: u128,
    },
    /// A computation on a thread of its own did not end as it should.
    #[error("{what} ended early: {source}")]
    Broken {
        /// What was being computed.
        what: &'static str,
        /// How it ended.
        source: tokio::task::JoinError,
    },
    /// The database gives no turn any more.
    #[error("the database gives no turn any more")]
    NoTurn,
    /// The program's own fallbacks are not of their shape.
    #[error("the parameters' fallbacks: {0}")]
    Fallbacks(serde_json::Error),
    /// A command could not do what it was asked: said to the operator.
    #[error("{0}")]
    Command(String),
}

impl Error {
    /// What failed, one fixed word for each case, said before the error's own
    /// text.
    #[must_use]
    pub fn what_failed(&self) -> &'static str {
        match self {
            Self::Kernel(KernelError::Log(_)) => "log",
            Self::Kernel(_) | Self::NoTurn => "database",
            Self::TimedOut { .. } => "timed out",
            Self::Io { .. } | Self::NotJson { .. } => "file",
            Self::Broken { .. } | Self::Fallbacks(_) => "program",
            Self::Command(_) => "command",
        }
    }

    /// The error as it is shown: what failed, then its text.
    #[must_use]
    pub fn said(&self) -> String {
        format!("{}: {self}", self.what_failed())
    }

    /// Whether a call of the kernel got no answer, so that its connection is
    /// not to be used again.
    #[must_use]
    pub fn is_unanswered(&self) -> bool {
        matches!(self, Self::Kernel(e) if e.outcome() == Some(Outcome::NotKnown))
    }

    /// Whether the kernel refused a call for its own sake: made again as it
    /// is, it would be refused again.
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::Kernel(e) if e.failure().is_some_and(Failure::is_final))
    }
}

/// The crate's result.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a line gives no facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotRead {
    /// It is not of the form its type has.
    #[error("not of its form")]
    Form,
    /// It has no time.
    #[error("without a time")]
    Time,
}

/// `step`, unless it runs past `limit`. The kernel limits its own calls.
///
/// # Errors
///
/// [`Error::TimedOut`] when `step` ran past `limit`, else `step`'s own error.
pub async fn within<T, E: Into<Error>>(
    limit: Duration,
    what: &'static str,
    step: impl Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    match tokio::time::timeout(limit, step).await {
        Ok(out) => out.map_err(Into::into),
        Err(_) => Err(Error::TimedOut {
            what,
            limit_ms: limit.as_millis(),
        }),
    }
}

/// `computing`, on a thread that may be kept busy, for at most `limit`.
pub(crate) async fn apart<T: Send + 'static>(
    limit: Duration,
    what: &'static str,
    computing: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let computed = async {
        let ended = tokio::task::spawn_blocking(computing).await;
        ended.map_err(|source| Error::Broken { what, source })
    };
    within(limit, what, computed).await
}

/// `n` as a u64: a length that fits in memory always fits.
#[must_use]
pub fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}
