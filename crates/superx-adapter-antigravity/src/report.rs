//! What a pass did, and its lines of the log (spec step 13).

use std::path::Path;
use std::time::Duration;

use crate::follow::Took;
use crate::params;
use crate::transcript::Transcript;
use crate::{Error, ADAPTER_NAME};

/// How a pass went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It looked at every transcript it found.
    Ran,
    /// The operator switched the adapter off: it captured nothing.
    Disabled,
    /// `attr_antigravity_poll_secs` is 0: it captured nothing.
    Paused,
    /// A parameter that decides what is captured, or as what, holds a
    /// value of the wrong shape: it captured nothing (spec step 11).
    Refused,
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it went.
    pub outcome: Outcome,
    /// Transcripts whose file was read.
    pub read: u64,
    /// Rows written.
    pub lines: u64,
    /// Lines of white space only: captured past, never a row (step 5).
    pub blank: u64,
    /// Bytes captured.
    pub bytes: u64,
    /// Cursors written.
    pub cursors: u64,
    /// Transcripts whose try failed.
    pub failed: u64,
    /// Whether a read moved an offset and stopped at
    /// `attr_antigravity_pass_bytes`, leaving bytes unread.
    pub more: bool,
    /// Whether a stop ended it before every transcript was looked at.
    pub stopped: bool,
}

impl Report {
    pub(crate) fn of(outcome: Outcome) -> Self {
        Self {
            outcome,
            read: 0,
            lines: 0,
            blank: 0,
            bytes: 0,
            cursors: 0,
            failed: 0,
            more: false,
            stopped: false,
        }
    }

    pub(crate) fn add(&mut self, took: &Took) {
        self.read += took.read;
        self.lines += took.lines;
        self.blank += took.blank;
        self.bytes += took.bytes;
        self.cursors += took.cursors;
        self.more |= took.more && took.bytes > 0;
        self.stopped |= took.stopped;
    }

    /// Whether it wrote a row or a cursor.
    #[must_use]
    pub fn wrote(&self) -> bool {
        self.lines > 0 || self.cursors > 0
    }
}

/// The log line of a pass (spec step 13): info when it wrote, debug when it
/// did not, so an idle adapter is silent at info.
pub fn log_pass(report: &Report, elapsed: Duration) {
    if report.wrote() {
        log_wrote(report, elapsed.as_millis());
    } else {
        log_idle(report, elapsed.as_millis());
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_wrote(report: &Report, elapsed_ms: u128) {
    tracing::info!(target: ADAPTER_NAME, transcripts = report.read, lines = report.lines, blank = report.blank, bytes = report.bytes, cursors = report.cursors, failed = report.failed, more = report.more, elapsed_ms, "pass");
}

fn log_idle(report: &Report, elapsed_ms: u128) {
    tracing::debug!(target: ADAPTER_NAME, outcome = ?report.outcome, failed = report.failed, blank = report.blank, elapsed_ms, "pass wrote nothing");
}

pub(crate) fn log_none_found(root: &Path) {
    tracing::debug!(target: ADAPTER_NAME, root = %root.display(), "no transcript found");
}

pub(crate) fn log_refused(s: &params::Setting) {
    tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, stops_capture = s.stops_capture, "a value of the wrong shape is refused");
}

pub(crate) fn log_failed(t: &Transcript, e: &Error, retry_in_secs: Option<u64>) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %t.conversation, file = %t.path.display(), error = %e, retry_in_secs, "a transcript failed this pass; it is tried again after retry_in_secs, or when the parameter changes");
}

pub(crate) fn log_unrecorded(t: &Transcript, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %t.conversation, file = %t.path.display(), error = %e, "the failure could not be recorded");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_wrote_when_it_wrote_a_row_or_a_cursor() {
        let mut r = Report::of(Outcome::Ran);
        assert!(!r.wrote());
        r.add(&Took {
            cursors: 1,
            ..Took::default()
        });
        assert!(r.wrote());
        assert!(!r.more);
        r.add(&Took {
            read: 1,
            lines: 2,
            bytes: 10,
            more: true,
            ..Took::default()
        });
        assert_eq!(
            (r.read, r.lines, r.bytes, r.cursors, r.more),
            (1, 2, 10, 1, true)
        );
    }
}
