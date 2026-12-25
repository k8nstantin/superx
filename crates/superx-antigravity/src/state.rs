//! What the running adapter writes down for `status`: its parameters as they
//! stand, how far each transcript is captured, and what failed.
//!
//! The kernel finds a name only for the program that owns it, and makes it
//! when it is not there. So a command that must write nothing cannot ask the
//! database; the running adapter knows, and says it in one file of its own
//! folder. It holds no line's text.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::capture::{Capture, Progress};
use crate::params::{Params, Setting};
use crate::waits::retry_wait;
use crate::{within, Error, Result, ADAPTER_NAME};

/// One parameter as it stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// Its name.
    pub name: String,
    /// The value in force; null when a refused value stops capture.
    pub value: serde_json::Value,
    /// Whether a value is set, a refused one included.
    pub set: bool,
    /// Whether the value set is of the wrong shape.
    pub refused: bool,
    /// Whether that stops capture.
    pub stops: bool,
    /// The shape a value must take.
    pub wanted: String,
}

impl From<&Setting> for Shown {
    fn from(s: &Setting) -> Self {
        Self {
            name: s.name.to_string(),
            value: s.value.clone(),
            set: s.set,
            refused: s.refused,
            stops: s.stops,
            wanted: s.wanted.to_string(),
        }
    }
}

/// What failed, and when it is tried again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    /// What failed, by one word, and why.
    pub error: String,
    /// When it is tried again; none when it waits for a parameter to change.
    pub retry_at: Option<DateTime<Utc>>,
}

/// How far one transcript is captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captured {
    /// The conversation id.
    pub conversation: String,
    /// The transcript's path.
    pub file: String,
    /// The offset captured up to; none when it is not known.
    pub offset: Option<u64>,
    /// The rows it gave; none when they are not known.
    pub lines: Option<u64>,
    /// Why its last try failed.
    pub failed: Option<Trouble>,
}

/// All of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// When what it says last changed.
    pub changed_at: DateTime<Utc>,
    /// Every parameter, in the order status lists them.
    pub parameters: Vec<Shown>,
    /// The last pass's failure, when it failed whole.
    pub pass_failed: Option<Trouble>,
    /// Every transcript seen.
    pub transcripts: Vec<Captured>,
}

impl State {
    /// What the file at `path` says, read within `limit`; none when there is
    /// no file: the adapter never ran.
    ///
    /// # Errors
    ///
    /// It cannot be read, not inside `limit`, or is not what the adapter
    /// writes.
    pub async fn read(path: &Path, limit: Duration) -> Result<Option<Self>> {
        let reading = async {
            // bounded-by: the adapter's own file, a few hundred bytes for each conversation.
            match tokio::fs::read(path).await {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(source) => Err(Error::Io {
                    path: path.to_path_buf(),
                    source,
                }),
            }
        };
        let bytes = within(limit, "reading what the adapter wrote down", reading).await?;
        let read = bytes.map(|bytes| serde_json::from_slice(&bytes));
        read.transpose().map_err(|source| Error::NotJson {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Writes it at `path` within `limit`, whole or not at all: to a file
    /// beside it, which then takes its name.
    async fn write(&self, path: &Path, limit: Duration) -> Result<()> {
        let failed = |source| Error::Io {
            path: path.to_path_buf(),
            source,
        };
        let bytes = serde_json::to_vec(self).map_err(|source| Error::NotJson {
            path: path.to_path_buf(),
            source,
        })?;
        let beside = path.with_extension("json.new");
        let writing = async {
            tokio::fs::write(&beside, bytes).await.map_err(failed)?;
            tokio::fs::rename(&beside, path).await.map_err(failed)
        };
        within(limit, "writing down what status shows", writing).await
    }
}

/// When it is written again after a failure, and the wait that came of it.
#[derive(Debug, Clone, Copy)]
struct Failing {
    next: Duration,
    wait: Duration,
}

/// Keeps the file as the adapter goes: written after a pass in which what it
/// says changed. When that fails, capture goes on and it is tried again at
/// growing waits.
#[derive(Debug)]
pub struct Keeper {
    path: PathBuf,
    /// The time of day at which the passes' clock was at zero.
    zero: DateTime<Utc>,
    written: Option<State>,
    /// What a failure to write it left to wait for.
    failing: Option<Failing>,
}

impl Keeper {
    /// Of the file at `path`, for passes whose clock was at zero at `zero`.
    #[must_use]
    pub fn new(path: PathBuf, zero: DateTime<Utc>) -> Self {
        Self {
            path,
            zero,
            written: None,
            failing: None,
        }
    }

    /// Writes what `capture` knows at `now`, when it changed; `pass_failed` is
    /// why the last pass failed whole and when the next one is.
    pub async fn note(
        &mut self,
        capture: &Capture,
        pass_failed: Option<(String, Duration)>,
        now: Duration,
    ) {
        if self.failing.is_some_and(|failing| now < failing.next) {
            return;
        }
        let mut state = self.state_of(capture, pass_failed, now);
        if let Some(written) = &self.written {
            let changed_at = std::mem::replace(&mut state.changed_at, written.changed_at);
            if state == *written {
                return;
            }
            state.changed_at = changed_at;
        }
        match state.write(&self.path, capture.params().call_limit()).await {
            Ok(()) => (self.written, self.failing) = (Some(state), None),
            Err(e) => self.failed(&e, now, capture.params()),
        }
    }

    fn failed(&mut self, e: &Error, now: Duration, params: &Params) {
        let wait = retry_wait(self.failing.map(|failing| failing.wait), params);
        self.failing = Some(Failing {
            next: now.saturating_add(wait),
            wait,
        });
        tracing::warn!(target: ADAPTER_NAME, file = %self.path.display(), error = %e, retry_in_secs = wait.as_secs(), "what status shows could not be written down; it is written after retry_in_secs");
    }

    fn state_of(
        &self,
        capture: &Capture,
        pass_failed: Option<(String, Duration)>,
        now: Duration,
    ) -> State {
        let trouble = |error, next: Option<Duration>| Trouble {
            error,
            retry_at: next.map(|next| self.time_of_day(next)),
        };
        let captured = |p: Progress| Captured {
            conversation: p.place.conversation,
            file: p.place.path.to_string_lossy().into_owned(),
            offset: p.captured.map(|to| to.offset),
            lines: p.captured.map(|to| to.lines),
            failed: p.failed.map(|(error, next)| trouble(error, next)),
        };
        State {
            changed_at: self.time_of_day(now),
            parameters: capture.settings().iter().map(Shown::from).collect(),
            pass_failed: pass_failed.map(|(error, next)| trouble(error, Some(next))),
            transcripts: capture.progress().into_iter().map(captured).collect(),
        }
    }

    /// The time of day the passes' clock is at `at`.
    fn time_of_day(&self, at: Duration) -> DateTime<Utc> {
        chrono::TimeDelta::from_std(at)
            .ok()
            .and_then(|at| self.zero.checked_add_signed(at))
            .unwrap_or(DateTime::<Utc>::MAX_UTC)
    }
}
