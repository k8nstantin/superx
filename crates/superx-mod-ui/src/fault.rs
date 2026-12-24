//! What can go wrong in the executable `superx-ui` itself, outside the
//! server's routes: each kind a value, none matched by its text.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

/// What went wrong.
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
    /// A call ran past its time limit.
    #[error("{what} took longer than {limit_ms} ms")]
    TimedOut {
        /// What was being done.
        what: &'static str,
        /// The limit it ran past.
        limit_ms: u128,
    },
    /// A command could not do what it was asked: said to the operator.
    #[error("{0}")]
    Command(String),
}

impl Error {
    /// What failed, one fixed word for each case, said before the error's
    /// own text.
    #[must_use]
    pub fn what_failed(&self) -> &'static str {
        match self {
            Self::Kernel(_) | Self::Unreachable { .. } => "database",
            Self::TimedOut { .. } => "timed out",
            Self::Io { .. } | Self::ParamsFile { .. } => "file",
            Self::Command(_) => "command",
        }
    }

    /// The error as a command prints it: what failed, then its text.
    #[must_use]
    pub fn said(&self) -> String {
        format!("{}: {self}", self.what_failed())
    }
}

/// The executable's result.
pub type Result<T> = std::result::Result<T, Error>;

/// `step`, unless it runs past `limit`: every call the executable makes to
/// the database outside the server goes through here.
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
        Err(_) => Err(Error::TimedOut { what, limit_ms: limit.as_millis() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call that never answers is cut at the limit and said as timed out;
    /// one that answers in time gives its own answer or its own error.
    #[tokio::test(start_paused = true)]
    async fn a_call_that_never_answers_is_cut_at_the_limit() {
        let limit = crate::process::Bounds::of_the_process().call;
        let never = std::future::pending::<std::result::Result<(), Error>>();
        let cut = within(limit, "waiting for nothing", never).await.expect_err("cut");
        assert!(matches!(cut, Error::TimedOut { what: "waiting for nothing", limit_ms: 10_000 }), "{cut:?}");
        assert_eq!(cut.said(), "timed out: waiting for nothing took longer than 10000 ms");
        let answered = within(limit, "answering", async { Ok::<_, Error>(7) }).await;
        assert!(matches!(answered, Ok(7)), "{answered:?}");
        let refused = within(limit, "refusing", async { Err::<(), _>(Error::Command("no".into())) }).await;
        assert!(matches!(refused, Err(Error::Command(_))), "{refused:?}");
    }
}
