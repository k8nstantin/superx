//! What the running adapter writes down for `status`: its parameters as they
//! stand, how far each transcript is captured, how many side files are, and what
//! waits.
//!
//! The kernel finds a name only for the program that owns it, and makes it
//! when it is not there. So a command that must write nothing cannot ask the
//! database; the running adapter knows, and says it in one file of its own
//! folder. It holds no line's text.

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::capture::Capture;
use crate::params::Setting;
use crate::progress::{Progress, Transcript, Waiting};
use crate::waits::{self, retry_wait};
use crate::{jsonfile, tree, Error, ADAPTER_NAME};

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
    /// When it is tried again; none when it waits for a parameter or the file
    /// to change.
    pub retry_at: Option<DateTime<Utc>>,
}

/// How far one transcript is captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captured {
    /// Its session's id.
    pub session: Option<String>,
    /// The transcript's path.
    pub file: String,
    /// The offset captured up to; none when it is not known.
    pub offset: Option<u64>,
    /// The rows it gave; none when they are not known.
    pub lines: Option<u64>,
    /// Why its last try failed.
    pub failed: Option<Trouble>,
}

/// A side file that is there and not captured as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideFile {
    /// Its session's id, when it has one.
    pub session: Option<String>,
    /// Its path.
    pub file: String,
    /// Why its last try failed; none when it was not tried yet.
    pub failed: Option<Trouble>,
}

/// The side files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideFiles {
    /// How many are captured, those that are gone since included.
    pub captured: usize,
    /// Those that wait.
    pub waiting: Vec<SideFile>,
}

/// A folder that could not be listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// Its path.
    pub folder: String,
    /// Why.
    pub failed: Trouble,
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
    /// The side files.
    pub side_files: SideFiles,
    /// The folders that could not be listed.
    pub folders: Vec<Folder>,
}

/// Keeps the file as the adapter goes: written after a pass in which what it
/// says changed, no more often than `attr_claude_code_status_secs`, and at the
/// end. When that fails, capture goes on and it is tried again at growing
/// waits.
#[derive(Debug)]
pub struct Keeper {
    path: PathBuf,
    /// The time of day at which the passes' clock was at zero.
    zero: DateTime<Utc>,
    written: Option<State>,
    /// The last pass's failure, when it failed whole.
    pass_failed: Option<Trouble>,
    /// The time from which it may be written again.
    next: Duration,
    /// The wait the last failure to write it came to; none when it did not
    /// fail.
    failing: Option<Duration>,
}

impl Keeper {
    /// Of the file at `path`, for passes whose clock was at zero at `zero`.
    #[must_use]
    pub fn new(path: PathBuf, zero: DateTime<Utc>) -> Self {
        Self {
            path,
            zero,
            written: None,
            pass_failed: None,
            next: Duration::ZERO,
            failing: None,
        }
    }

    /// A pass ended at `now`: what `capture` knows is written when it changed
    /// and its time has come. `pass_failed` is why the pass failed whole and
    /// when the next one is.
    pub async fn note(
        &mut self,
        capture: &Capture,
        pass_failed: Option<(String, Duration)>,
        now: Duration,
    ) {
        self.pass_failed = pass_failed.map(|(error, next)| self.trouble(error, Some(next)));
        if now < self.next {
            return;
        }
        let params = capture.params();
        match self.write(capture, now, params.call_limit()).await {
            Ok(Wrote::Nothing) => {}
            Ok(Wrote::It) => {
                let every = Duration::from_secs(params.status_secs);
                (self.next, self.failing) = (now.saturating_add(every), None);
            }
            Err(e) => {
                let wait = retry_wait(self.failing, params);
                (self.next, self.failing) = (now.saturating_add(wait), Some(wait));
                log_not_written(self, &e, wait);
            }
        }
    }

    /// The adapter ends at `now`: what changed since it was last written is
    /// written whatever its time, inside `limit`.
    pub async fn note_last(&mut self, capture: &Capture, now: Duration, limit: Duration) {
        if let Err(e) = self.write(capture, now, limit).await {
            log_not_written_at_the_end(self, &e);
        }
    }

    async fn write(
        &mut self,
        capture: &Capture,
        now: Duration,
        limit: Duration,
    ) -> Result<Wrote, Error> {
        let mut state = self.state_of(capture, now);
        if let Some(written) = &self.written {
            let changed_at = std::mem::replace(&mut state.changed_at, written.changed_at);
            if state == *written {
                return Ok(Wrote::Nothing);
            }
            state.changed_at = changed_at;
        }
        jsonfile::write(&self.path, &state, limit).await?;
        self.written = Some(state);
        Ok(Wrote::It)
    }

    fn trouble(&self, error: String, next: Option<Duration>) -> Trouble {
        Trouble {
            error,
            retry_at: next.map(|next| self.time_of_day(next)),
        }
    }

    fn state_of(&self, capture: &Capture, now: Duration) -> State {
        let trouble = |t: waits::Trouble| self.trouble(t.error, t.next);
        let captured = |t: Transcript| Captured {
            session: t.session,
            file: t.file,
            offset: t.captured.map(|to| to.offset),
            lines: t.captured.map(|to| to.lines),
            failed: t.failed.map(trouble),
        };
        let waiting = |w: Waiting| SideFile {
            session: w.session,
            file: w.file,
            failed: w.failed.map(trouble),
        };
        let folder = |(path, why): (PathBuf, waits::Trouble)| Folder {
            folder: tree::key(&path),
            failed: trouble(why),
        };
        let progress: Progress = capture.progress();
        State {
            changed_at: self.time_of_day(now),
            parameters: capture.settings().iter().map(Shown::from).collect(),
            pass_failed: self.pass_failed.clone(),
            transcripts: progress.transcripts.into_iter().map(captured).collect(),
            side_files: SideFiles {
                captured: progress.side_files_captured,
                waiting: progress
                    .side_files_waiting
                    .into_iter()
                    .map(waiting)
                    .collect(),
            },
            folders: progress.folders.into_iter().map(folder).collect(),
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

/// What a write came to.
enum Wrote {
    /// Nothing changed.
    Nothing,
    /// The file.
    It,
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_not_written(keeper: &Keeper, e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, file = %keeper.path.display(), error = %e, retry_in_secs = wait.as_secs(), "what status shows could not be written down; it is written after retry_in_secs");
}

fn log_not_written_at_the_end(keeper: &Keeper, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, file = %keeper.path.display(), error = %e, "what status shows could not be written down at the end; the next start writes it");
}
