//! The Antigravity capture adapter (#628): its own executable,
//! `superx-antigravity`, on the kernel `superx-jeffe`. It follows the text
//! transcript Antigravity (Google's terminal agent, `agy`) writes for each
//! conversation and captures every line, whole and once, as rows of the shape
//! every adapter writes (`specs/adapters/contract.xml`).
//!
//! Forked on 2026-12-25 from `crates/superx-adapter-antigravity`, which runs on
//! the old kernel and stays until the operator takes it away: the names in the
//! database, the parameters and the saved positions are the same, so either
//! goes on where the other stopped. No crate depends on this one, and it shares
//! no code with another adapter.
//!
//! - [`transcript`] finds transcripts and cuts complete lines; [`line`] says
//!   what one line is; [`rows`] what is written for it;
//! - [`capture`] is one pass, [`follow`] one try of one transcript, [`waits`]
//!   what failed and is left alone for a while, [`report`] what a pass did;
//! - [`names`] what the adapter is called in the database, and its start;
//!   [`params`] its parameters; [`instance`] the instance;
//! - [`serve`] the running process: its loop, its waits and its stop;
//!   [`daemon`] starting and stopping it from outside;
//! - [`state`] what the running adapter writes down for [`status`] to show.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

pub mod capture;
pub mod daemon;
pub mod follow;
pub mod instance;
pub mod line;
pub mod names;
pub mod params;
pub mod report;
pub mod rows;
pub mod serve;
pub mod state;
pub mod status;
pub mod transcript;
pub mod waits;

use superx_jeffe::value::{RecordId, ToSql};
use superx_jeffe::{Failure, KernelError, Outcome};

/// The adapter's registry name, the name of its folder in the instance, and
/// the target of its log lines.
pub const ADAPTER_NAME: &str = "adapter_antigravity";

/// The executable's name, as the system reports a running one.
pub const EXE_NAME: &str = "superx-antigravity";

/// The lock file's name: the one `superx-adapter-antigravity` takes, so the
/// system lets only one of the two run on an instance.
pub const LOCK_FILE: &str = "superx-adapter-antigravity.lock";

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
    /// A look at a file or a read of one ran past its time limit
    /// (`attr_antigravity_call_secs`).
    #[error("{what} took longer than {limit_ms} ms")]
    TimedOut {
        /// What was being done.
        what: &'static str,
        /// The limit it ran past.
        limit_ms: u128,
    },
    /// A line longer than `attr_antigravity_line_bytes_max`: never cut and
    /// never sent, its transcript waits at it.
    #[error(
        "the line at byte {offset} is longer than {max_bytes} bytes ({seen_bytes} bytes seen)"
    )]
    LineTooLong {
        /// The byte offset the line starts at.
        offset: u64,
        /// The bytes of it seen before the read stopped.
        seen_bytes: u64,
        /// `attr_antigravity_line_bytes_max` when it was seen.
        max_bytes: u64,
        /// The file's size when it was seen.
        file_bytes: u64,
    },
    /// A position in a shape the adapter never writes.
    #[error("the position {} holds no file with a whole offset and lines", id.to_sql())]
    BadPosition {
        /// The position's row.
        id: Box<RecordId>,
    },
    /// The operator's on/off switch holds a value that is neither.
    #[error("the adapter's switch holds neither \"enabled\" nor \"disabled\"")]
    BadSwitch,
    /// A command could not do what it was asked: said to the operator.
    #[error("{0}")]
    Command(String),
}

impl Error {
    /// What failed, one fixed word for each case, said before the error's
    /// own text wherever status prints it.
    #[must_use]
    pub fn what_failed(&self) -> &'static str {
        match self {
            Self::Kernel(KernelError::Log(_)) => "log",
            Self::Kernel(_) => "database",
            Self::TimedOut { .. } => "timed out",
            Self::Io { .. } | Self::NotJson { .. } => "file",
            Self::BadPosition { .. } => "position",
            Self::BadSwitch => "switch",
            Self::LineTooLong { .. } => "line",
            Self::Command(_) => "command",
        }
    }

    /// The error as status prints it: what failed, then its text.
    #[must_use]
    pub fn said(&self) -> String {
        format!("{}: {self}", self.what_failed())
    }

    /// Whether a call of the kernel got no answer, so that what it did is not
    /// known and its connection is not to be used again.
    #[must_use]
    pub fn is_unanswered(&self) -> bool {
        matches!(self, Self::Kernel(e) if e.outcome() == Some(Outcome::NotKnown))
    }

    /// Whether the kernel refused a write for its own sake: sent again as it
    /// is, it would be refused again.
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::Kernel(e) if e.failure().is_some_and(Failure::is_final))
    }
}

/// The crate's result.
pub type Result<T> = std::result::Result<T, Error>;

/// `step`, unless it runs past `limit`: every look at a file and every read of
/// one goes through here. The kernel limits its own calls.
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

/// `n` as the u64 every offset and size is: a length that fits in memory
/// always fits.
#[must_use]
pub fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}
