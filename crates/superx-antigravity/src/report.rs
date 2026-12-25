//! What a pass did, and its one line of the log (spec step 13).

use std::time::Duration;

use crate::ADAPTER_NAME;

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
    /// refused value: it captured nothing.
    Refused,
}

/// What one pass did, a try that then failed included: the rows and the
/// cursor such a try wrote are counted as every other's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it went.
    pub outcome: Outcome,
    /// Transcripts found, the ones waiting for their next try included.
    pub found: u64,
    /// Transcripts whose file was read.
    pub read: u64,
    /// Rows written, one for each line of a transcript that is not blank.
    pub lines: u64,
    /// Lines of white space only: captured past, never a row (step 5).
    pub blank: u64,
    /// Rows written about a transcript: replaced, moved, or a failed try.
    pub events: u64,
    /// Bytes read.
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
    /// Nothing done yet.
    #[must_use]
    pub fn of(outcome: Outcome) -> Self {
        Self {
            outcome,
            found: 0,
            read: 0,
            lines: 0,
            blank: 0,
            events: 0,
            bytes: 0,
            cursors: 0,
            failed: 0,
            more: false,
            stopped: false,
        }
    }

    /// Whether it wrote a row or a cursor.
    #[must_use]
    pub fn wrote(&self) -> bool {
        self.lines > 0 || self.events > 0 || self.cursors > 0
    }

    /// Why it wrote nothing.
    fn why_nothing(&self) -> &'static str {
        match self.outcome {
            Outcome::Disabled => "disabled",
            Outcome::Paused => "paused",
            Outcome::Refused => "a value that stops capture is refused",
            Outcome::Ran if self.found == 0 => "no transcript found",
            Outcome::Ran if self.failed > 0 => "every try failed",
            Outcome::Ran => "idle",
        }
    }
}

/// The log line of a pass: info when it wrote, debug when it did not, so an
/// idle adapter is silent at info.
pub fn log(report: &Report, elapsed: Duration) {
    if report.wrote() {
        log_wrote(report, elapsed.as_millis());
    } else {
        log_nothing(report, elapsed.as_millis());
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_wrote(report: &Report, elapsed_ms: u128) {
    tracing::info!(target: ADAPTER_NAME, transcripts = report.read, lines = report.lines, blank = report.blank, events = report.events, bytes = report.bytes, cursors = report.cursors, failed = report.failed, more = report.more, elapsed_ms, "pass");
}

fn log_nothing(report: &Report, elapsed_ms: u128) {
    tracing::debug!(target: ADAPTER_NAME, why = report.why_nothing(), blank = report.blank, failed = report.failed, elapsed_ms, "pass wrote nothing");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_wrote_when_it_wrote_a_row_or_a_cursor() {
        let none = Report::of(Outcome::Ran);
        assert!(!none.wrote());
        for wrote in [
            Report {
                lines: 1,
                ..none.clone()
            },
            Report {
                events: 1,
                ..none.clone()
            },
            Report { cursors: 1, ..none },
        ] {
            assert!(wrote.wrote(), "{wrote:?}");
        }
    }

    #[test]
    fn a_pass_that_wrote_nothing_says_which_kind_it_was() {
        let of = |outcome, found, failed| {
            Report {
                found,
                failed,
                ..Report::of(outcome)
            }
            .why_nothing()
        };
        assert_eq!(of(Outcome::Disabled, 0, 0), "disabled");
        assert_eq!(of(Outcome::Paused, 0, 0), "paused");
        assert_eq!(
            of(Outcome::Refused, 0, 0),
            "a value that stops capture is refused"
        );
        assert_eq!(of(Outcome::Ran, 0, 0), "no transcript found");
        assert_eq!(of(Outcome::Ran, 2, 0), "idle");
        assert_eq!(of(Outcome::Ran, 2, 1), "every try failed");
    }
}
