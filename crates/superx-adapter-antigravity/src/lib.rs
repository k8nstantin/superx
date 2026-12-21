//! The Antigravity capture adapter (#578): its own executable,
//! `superx-adapter-antigravity`, beside the `superx` daemon and independent
//! of it. It follows the text transcript Antigravity (Google's terminal
//! agent, `agy`) writes for each conversation and captures every line, whole
//! and once, into the kernel's `message` and `telemetry_stream` tables
//! through the kernel's public verbs.
//!
//! It is in no kernel list (`ADAPTERS`, `KERNEL_MODULES`) and no crate
//! depends on it: a hang, a crash or an error in it cannot reach capture or
//! another adapter, and it is added and removed without touching the kernel.
//!
//! - [`transcript`] finds transcripts and cuts complete lines;
//! - [`line`] turns one line into what is written;
//! - [`capture`] is one pass;
//! - [`params`] the parameters, [`registry`] the registry order,
//!   [`instance`] the instance, [`daemon`] the process, [`status`] status.

use std::path::PathBuf;

pub mod capture;
pub mod daemon;
pub mod instance;
pub mod line;
pub mod params;
pub mod registry;
pub mod status;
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
pub const EXE_NAME: &str = "superx-adapter-antigravity";

/// What went wrong. Each kind is a value; none is matched by its text.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The kernel refused or could not answer.
    #[error(transparent)]
    Kernel(#[from] superx_kernel::KernelError),
    /// A file or folder could not be read.
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: std::io::Error },
    /// A call ran past its time limit (`attr_antigravity_call_secs`).
    #[error("{what} took longer than {secs} s")]
    TimedOut { what: &'static str, secs: u64 },
    /// A row the adapter wrote reads back in a shape it never writes.
    #[error("{0}")]
    Corrupt(String),
    /// A command could not do what it was asked: said to the operator.
    #[error("{0}")]
    Command(String),
}

/// The crate's result.
pub type Result<T> = std::result::Result<T, Error>;
