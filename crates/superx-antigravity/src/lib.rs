//! The Antigravity capture adapter (#628): its own executable,
//! `superx-antigravity`, beside the `superx` daemon and independent
//! of it. It follows the text transcript Antigravity (Google's terminal
//! agent, `agy`) writes for each conversation and captures every line, whole
//! and once, into the kernel's `message` and `telemetry_stream` tables
//! through the kernel's public verbs.
//!
//! Forked from `crates/superx-adapter-antigravity` on 2026-12-25 (#628), which
//! stays as it is until the operator takes it away.
//!
//! It is in no kernel list (`ADAPTERS`, `KERNEL_MODULES`) and no crate
//! depends on it: a hang, a crash or an error in it cannot reach capture or
//! another adapter, and it is added and removed without touching the kernel.
//!
//! - [`transcript`] finds transcripts and cuts complete lines;
//! - [`line`] turns one line into what is written;
//! - [`store`] is every call to the database;
//! - [`capture`] is one pass, [`follow`] one try of one transcript,
//!   [`report`] what a pass did;
//! - [`params`] the parameters, [`registry`] the registry order,
//!   [`instance`] the instance;
//! - [`serve`] the running process: its loop, its waits and its stop;
//!   [`daemon`] starting and stopping it from outside;
//! - [`status`] status.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

pub mod capture;
pub mod daemon;
pub mod follow;
pub mod instance;
pub mod line;
pub mod params;
pub mod registry;
pub mod report;
pub mod serve;
pub mod status;
pub mod store;
pub mod transcript;

/// The adapter's registry name, the name of its folder in the instance, and
/// the target of its log lines.
pub const ADAPTER_NAME: &str = "adapter_antigravity";

/// The agent it captures: a session is named `antigravity/<conversation id>`.
pub const AGENT_NAME: &str = "antigravity";

/// The cursor type of a transcript's read position.
pub const CURSOR_TYPE: &str = "antigravity_transcript_offset";

/// The cursor type's category, as every capture cursor's.
pub const CURSOR_CATEGORY: &str = "telemetry";

/// What the cursor type records.
pub const CURSOR_DESCRIPTION: &str = "Antigravity transcript read position (byte offset)";

/// The executable's name, as the system reports a running one.
pub const EXE_NAME: &str = "superx-antigravity";

/// The lock file's name: the one `superx-adapter-antigravity` takes, so the
/// system lets only one of the two run on an instance.
pub const LOCK_FILE: &str = "superx-adapter-antigravity.lock";

/// What went wrong. Each kind is a value; none is matched by its text.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The kernel refused or could not answer.
    #[error(transparent)]
    Kernel(#[from] superx_kernel::KernelError),
    /// The instance's database refused the connection.
    #[error("cannot reach the substrate at {endpoint}: {source}")]
    Unreachable {
        /// Where the instance says its database is.
        endpoint: String,
        /// Why it could not be reached.
        source: Box<superx_kernel::KernelError>,
    },
    /// A file or folder could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// Why it could not.
        source: std::io::Error,
    },
    /// The instance's params file is not the JSON `superx` writes.
    #[error("{}: {source}", path.display())]
    ParamsFile {
        /// The params file.
        path: PathBuf,
        /// What is wrong with it.
        source: serde_json::Error,
    },
    /// A call ran past its time limit (`attr_antigravity_call_secs`).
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
    },
    /// A cursor in a shape the adapter never writes.
    #[error("cursor {id:?} holds no file with a whole offset and lines")]
    BadCursor {
        /// The cursor's row.
        id: Box<superx_kernel::types::RecordId>,
    },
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
            Self::Kernel(_) | Self::Unreachable { .. } => "database",
            Self::TimedOut { .. } => "timed out",
            Self::Io { .. } | Self::ParamsFile { .. } => "file",
            Self::BadCursor { .. } => "cursor",
            Self::LineTooLong { .. } => "line",
            Self::Command(_) => "command",
        }
    }

    /// The error as status prints it: what failed, then its text.
    #[must_use]
    pub fn said(&self) -> String {
        format!("{}: {self}", self.what_failed())
    }
}

/// The name of `conversation`'s session, as the kernel's capture makes it.
#[must_use]
pub fn session_name(conversation: &str) -> String {
    format!("{AGENT_NAME}/{conversation}")
}

/// The crate's result.
pub type Result<T> = std::result::Result<T, Error>;

/// `step`, unless it runs past `limit`: every call to the database and every
/// file read goes through here.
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
