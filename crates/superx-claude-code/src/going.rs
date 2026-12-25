//! What a pass works with once its parameters are read, and what becomes of
//! what fails in it: it waits, that is logged, and it is recorded in the
//! database when the file or the line was at fault.

use std::path::Path;
use std::time::Duration;

use crate::disk::Version;
use crate::owner::{record_failure, Held, On};
use crate::params;
use crate::report::{Cut, Report};
use crate::tree::{Owner, Place};
use crate::waits::{Of, Waits};
use crate::{len64, Error, ADAPTER_NAME};

/// What a pass is doing, for the line that says it was abandoned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InFlight {
    /// Opening a new connection, or reading the parameters and the switch.
    Settings,
    /// Listing the folders and looking at the files.
    Listing,
    /// Asking for the sessions and the positions of new owners.
    FirstSights,
    /// Sending an owner's batch kept from before.
    Kept(Owner),
    /// On one transcript.
    Transcript(Place),
    /// On the side files of an owner.
    SideFiles(Owner),
}

/// A pass on its way.
pub struct Going<'a> {
    /// The database, the names, the parameters and the stop.
    pub on: On<'a>,
    /// Its time, given by its caller.
    pub now: Duration,
    /// What waits.
    pub waits: &'a mut Waits,
    /// What it did.
    pub report: &'a mut Report,
    /// What it is doing.
    pub in_flight: &'a mut Option<InFlight>,
}

impl Going<'_> {
    /// Whether it ends here: a call got no answer, or a stop came.
    pub fn is_cut(&mut self) -> bool {
        if self.report.cut.is_none() && self.on.is_stopped() {
            self.report.cut = Some(Cut::Stop);
        }
        self.report.cut.is_some()
    }

    /// Whether the file at `place`, now of `version`, waits: for a time, since
    /// this pass too, or for being too large.
    pub fn is_waiting(&mut self, place: &Place, version: Version) -> bool {
        self.waits.holds(&Of::File(place.path.clone()), self.now)
            || (self.waits).holds_still(&place.path, version, self.on.params)
    }

    /// Whether `owner` waits.
    #[must_use]
    pub fn is_owner_waiting(&self, owner: &Owner) -> bool {
        self.waits.holds(&Of::Owner(owner.clone()), self.now)
    }

    /// `of` failed with `e`: how long it waits, when that is a time.
    fn failed(&mut self, of: Of, e: &Error) -> Option<Duration> {
        self.report.failed += 1;
        if e.is_unanswered() {
            self.report.cut = Some(Cut::NoAnswer);
        }
        self.waits.after(of, e, self.now, self.on.params)
    }

    /// The folder at `path` could not be listed. Not recorded: it is no one
    /// owner's.
    pub fn folder_failed(&mut self, path: &Path, e: &Error) {
        let wait = self.failed(Of::Folder(path.to_path_buf()), e);
        log_folder(path, e, wait);
    }

    /// An owner failed: nothing of it is tried before its wait is over. Not
    /// recorded: it would be written into what failed.
    pub fn owner_failed(&mut self, owner: &Owner, e: &Error) {
        let wait = self.failed(Of::Owner(owner.clone()), e);
        log_owner(owner, e, wait);
    }

    /// The first sights of all of `owners` failed as one: they wait together.
    pub fn first_sights_failed<'b>(&mut self, owners: impl Iterator<Item = &'b Owner>, e: &Error) {
        let waits: Vec<Option<Duration>> = owners
            .map(|owner| self.failed(Of::Owner(owner.clone()), e))
            .collect();
        let next = waits.iter().flatten().min().copied();
        log_first_sights(len64(waits.len()), e, next);
    }

    /// A file failed: it waits, that is logged, and it is recorded once for
    /// each try, when its owner is known: `held`.
    pub async fn file_failed(&mut self, held: Option<&Held>, place: &Place, e: &Error) {
        match self.failed(Of::File(place.path.clone()), e) {
            Some(wait) => log_file(place, e, wait),
            None => log_too_large(place, e),
        }
        let Some(held) = held.filter(|_| self.report.cut.is_none() && !self.on.is_stopped()) else {
            return;
        };
        if let Err(not) = record_failure(&self.on, held, (place, e), self.report).await {
            if not.is_unanswered() {
                self.report.cut = Some(Cut::NoAnswer);
            }
            log_unrecorded(place, &not);
        }
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_folder(path: &Path, e: &Error, wait: Option<Duration>) {
    let retry_in_secs = wait.map(|w| w.as_secs());
    tracing::warn!(target: ADAPTER_NAME, folder = %path.display(), error = %e, retry_in_secs, "a folder could not be listed; it is tried again after retry_in_secs");
}

fn log_file(place: &Place, e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, session = place.owner.session(), file = %place.path.display(), error = %e, retry_in_secs = wait.as_secs(), "a file failed; it is tried again after retry_in_secs");
}

fn log_owner(owner: &Owner, e: &Error, wait: Option<Duration>) {
    let retry_in_secs = wait.map(|w| w.as_secs());
    tracing::warn!(target: ADAPTER_NAME, session = owner.session(), error = %e, retry_in_secs, "a session's rows could not be written, or its position not read; nothing of it is tried before retry_in_secs");
}

fn log_first_sights(sessions: u64, e: &Error, wait: Option<Duration>) {
    let retry_in_secs = wait.map(|w| w.as_secs());
    tracing::warn!(target: ADAPTER_NAME, sessions, error = %e, retry_in_secs, "new sessions and their positions could not be had; they are asked for again after retry_in_secs");
}

fn log_too_large(place: &Place, e: &Error) {
    let parameter = if matches!(e, Error::LineTooLong { .. }) {
        params::LINE_BYTES_PARAM
    } else {
        params::FILE_BYTES_PARAM
    };
    tracing::warn!(target: ADAPTER_NAME, session = place.owner.session(), file = %place.path.display(), error = %e, parameter, "a file waits at what is larger than the parameter allows, until the parameter or the file is another");
}

fn log_unrecorded(place: &Place, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, session = place.owner.session(), file = %place.path.display(), error = %e, "a capture_error could not be written; it is not sent again");
}
