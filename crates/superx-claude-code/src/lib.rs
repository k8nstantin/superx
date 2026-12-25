//! The Claude Code capture adapter (#627): its own executable,
//! `superx-claude-code`, on the kernel `superx-jeffe`, writing rows of the
//! shape every adapter writes (`specs/adapters/contract.xml`).
//!
//! Copied on 2026-12-25 from `crates/superx-antigravity` at 5b879199. Nothing
//! is shared with it: what is the same in both is in both, so that a change for
//! one agent touches one crate. No crate depends on this one.
//!
//! What knows Claude Code is in four files: [`tree`] says which files are
//! transcripts, which side files, and whose each is; [`line`] what one line
//! is; [`side`] reads a side file whole; [`names`] what the adapter is called
//! in the database. What knows the database's rows is [`rows`]. The rest knows
//! neither:
//!
//! - [`read`] cuts complete lines out of a file; [`disk`] asks what a folder
//!   holds and how a file stands;
//! - [`capture`] is one pass: [`first`] the owners seen for the first time,
//!   [`turn`] one owner's turn, [`follow`] one try of one file, [`owner`] what
//!   is held of one, [`going`] what becomes of what fails, [`waits`] until
//!   when that is left alone, [`report`] what the pass did;
//! - [`params`] its parameters; [`instance`] the instance; [`carry`] the
//!   positions the capture before it handed over;
//! - [`serve`] the running process: its loop, its waits and its stop;
//!   [`daemon`] starting and stopping it from outside;
//! - [`progress`] how far everything is, which [`state`] writes down for
//!   [`status`] to show; [`jsonfile`] how.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

pub mod capture;
pub mod carry;
pub mod daemon;
pub mod disk;
pub mod first;
pub mod follow;
pub mod going;
pub mod instance;
pub mod jsonfile;
pub mod line;
pub mod names;
pub mod owner;
pub mod params;
pub mod progress;
pub mod read;
pub mod report;
pub mod rows;
pub mod serve;
pub mod side;
pub mod state;
pub mod status;
pub mod tree;
pub mod turn;
pub mod waits;

use superx_jeffe::value::{RecordId, ToSql};
use superx_jeffe::{Failure, KernelError, Outcome};

use crate::disk::Version;

/// The adapter's registry name, the name of its folder in the instance, and
/// the target of its log lines.
pub const ADAPTER_NAME: &str = "adapter_claude_code";

/// The executable's name, as the system reports a running one.
pub const EXE_NAME: &str = "superx-claude-code";

/// The lock file's name: the system lets only one of them run on an
/// instance.
pub const LOCK_FILE: &str = "superx-claude-code.lock";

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
    /// A folder's listing, a look at a file or a read of one ran past its limit
    /// (`attr_claude_code_call_secs`).
    #[error("{what} took longer than {limit_ms} ms")]
    TimedOut {
        /// What was being done.
        what: &'static str,
        /// The limit it ran past.
        limit_ms: u128,
    },
    /// A line longer than `attr_claude_code_line_bytes_max`: never cut and
    /// never sent, its transcript waits at it.
    #[error(
        "the line at byte {offset} is longer than {max_bytes} bytes ({seen_bytes} bytes seen)"
    )]
    LineTooLong {
        /// The byte offset the line starts at.
        offset: u64,
        /// The bytes of it seen before the read stopped.
        seen_bytes: u64,
        /// `attr_claude_code_line_bytes_max` when it was seen.
        max_bytes: u64,
        /// The file's size when it was seen.
        file_bytes: u64,
    },
    /// A side file larger than `attr_claude_code_file_bytes_max`: never cut
    /// and never sent.
    #[error("the file has {} bytes, more than {max_bytes}", version.bytes)]
    FileTooLarge {
        /// Its size and time when it was seen.
        version: Version,
        /// `attr_claude_code_file_bytes_max` when it was seen.
        max_bytes: u64,
    },
    /// A folder deeper in its project than `attr_claude_code_folder_depth_max`.
    #[error("{}: deeper than {max} folders in its project", path.display())]
    FolderTooDeep {
        /// The folder.
        path: PathBuf,
        /// `attr_claude_code_folder_depth_max` when it was found.
        max: u64,
    },
    /// A position in a shape the adapter never writes.
    #[error("the position {} does not name its files as the adapter writes them", id.to_sql())]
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
            Self::Io { .. } | Self::NotJson { .. } | Self::FileTooLarge { .. } => "file",
            Self::FolderTooDeep { .. } => "folder",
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
