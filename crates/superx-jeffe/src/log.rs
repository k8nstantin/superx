//! The log of a program: a file for each day, beside the database and not in
//! it, so that it can say that the database is gone.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::{ErrorCounter, WorkerGuard};
use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};
use tracing_subscriber::filter::{EnvFilter, ParseError};

use crate::error::Result;

/// Why a log could not be started.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    /// The filter is not one.
    #[error("the log filter is not a filter: {0}")]
    Filter(#[from] ParseError),
    /// The folder or the file could not be made.
    #[error("no log can be written in {}: {source}", .folder.display())]
    Folder {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: InitError,
    },
    /// This process has a log already.
    #[error("this process has a log already: {0}")]
    Started(Box<dyn std::error::Error + Send + Sync>),
}

/// A log that is being written. Held for the life of the program: when it is
/// dropped, what waits is written and the log ends.
#[derive(Debug)]
pub struct Log {
    dropped: ErrorCounter,
    _writer: WorkerGuard,
}

impl Log {
    /// How many lines were lost because more were waiting than the writer
    /// holds.
    #[must_use]
    pub fn dropped_lines(&self) -> usize {
        self.dropped.dropped_lines()
    }
}

/// Starts the log of this process: `{name}.{day}` in `folder`, which is made
/// when it is missing. `filter` is in the words of `RUST_LOG`. With `keep`,
/// only that many files stay; without it, all do.
///
/// # Errors
///
/// [`LogError`]: a filter that is none, a folder that cannot be written in, or
/// a log that is there already.
pub fn start(folder: &Path, name: &str, filter: &str, keep: Option<NonZeroUsize>) -> Result<Log> {
    let filter = EnvFilter::try_new(filter).map_err(LogError::Filter)?;
    let files = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(name);
    let files = match keep {
        Some(most) => files.max_log_files(most.get()),
        None => files,
    };
    let files = files.build(folder).map_err(|source| LogError::Folder {
        folder: folder.to_path_buf(),
        source,
    })?;
    let (writer, guard) = tracing_appender::non_blocking(files);
    let dropped = writer.error_counter();
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
        .map_err(LogError::Started)?;
    Ok(Log {
        dropped,
        _writer: guard,
    })
}
