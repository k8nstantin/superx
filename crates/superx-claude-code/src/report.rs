//! What a pass did, and its one line of the log.

use std::time::Duration;

use crate::ADAPTER_NAME;

/// How a pass went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It looked at every file it found.
    Ran,
    /// The operator switched the adapter off: it captured nothing.
    Disabled,
    /// `attr_claude_code_poll_secs` is 0: it captured nothing.
    Paused,
    /// A parameter that decides what is captured, or as what, holds a
    /// refused value: it captured nothing.
    Refused,
}

/// What ends a pass before its last file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// A stop.
    Stop,
    /// A call that got no answer: the next pass begins on a new connection.
    NoAnswer,
}

/// What one pass did, a try that then failed included: what such a
/// try wrote is counted as every other's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it went.
    pub outcome: Outcome,
    /// Files found, the ones waiting for their next try included.
    pub found: u64,
    /// Transcripts whose file was read.
    pub read: u64,
    /// Rows written, one for each line of a transcript that is not blank.
    pub lines: u64,
    /// Lines of white space only: captured past, never a row.
    pub blank: u64,
    /// Rows written about a file: a transcript replaced, or a failed try.
    pub events: u64,
    /// Rows written of side files, one for each version seen.
    pub side_files: u64,
    /// Bytes read.
    pub bytes: u64,
    /// Writes of lines, of side files, or of what happened to a transcript, each
    /// with the position after it.
    pub batches: u64,
    /// Files, folders and owners whose try failed.
    pub failed: u64,
    /// Whether a read moved an offset and stopped at
    /// `attr_claude_code_pass_bytes`, leaving bytes unread.
    pub more: bool,
    /// What ended it before every file was looked at.
    pub cut: Option<Cut>,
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
            side_files: 0,
            bytes: 0,
            batches: 0,
            failed: 0,
            more: false,
            cut: None,
        }
    }

    /// Whether it wrote a row or a position.
    #[must_use]
    pub fn wrote(&self) -> bool {
        self.lines > 0 || self.events > 0 || self.side_files > 0 || self.batches > 0
    }

    /// Why it wrote nothing.
    fn why_nothing(&self) -> &'static str {
        match self.outcome {
            Outcome::Disabled => "disabled",
            Outcome::Paused => "paused",
            Outcome::Refused => "a value that stops capture is refused",
            Outcome::Ran if self.found == 0 => "no file found",
            Outcome::Ran => "idle",
        }
    }
}

/// The log line of a pass: info when it wrote or something failed, debug when
/// neither, so an idle adapter is silent at info.
pub fn log(report: &Report, elapsed: Duration) {
    if report.wrote() || report.failed > 0 {
        log_wrote(report, elapsed.as_millis());
    } else {
        log_nothing(report, elapsed.as_millis());
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_wrote(report: &Report, elapsed_ms: u128) {
    tracing::info!(target: ADAPTER_NAME, transcripts = report.read, lines = report.lines, blank = report.blank, events = report.events, side_files = report.side_files, bytes = report.bytes, batches = report.batches, failed = report.failed, more = report.more, elapsed_ms, "pass");
}

fn log_nothing(report: &Report, elapsed_ms: u128) {
    tracing::debug!(target: ADAPTER_NAME, why = report.why_nothing(), elapsed_ms, "pass wrote nothing");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_wrote_when_it_wrote_a_row_or_a_position() {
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
            Report {
                side_files: 1,
                ..none.clone()
            },
            Report { batches: 1, ..none },
        ] {
            assert!(wrote.wrote(), "{wrote:?}");
        }
    }

    #[test]
    fn a_pass_that_wrote_nothing_says_which_kind_it_was() {
        let of = |outcome, found| {
            Report {
                found,
                ..Report::of(outcome)
            }
            .why_nothing()
        };
        assert_eq!(of(Outcome::Disabled, 0), "disabled");
        assert_eq!(of(Outcome::Paused, 0), "paused");
        assert_eq!(
            of(Outcome::Refused, 0),
            "a value that stops capture is refused"
        );
        assert_eq!(of(Outcome::Ran, 0), "no file found");
        assert_eq!(of(Outcome::Ran, 2), "idle");
    }
}
