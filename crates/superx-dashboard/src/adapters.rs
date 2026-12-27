//! How each adapter stands, from its own answer.
//!
//! Bytes that are on disk and not captured are normal for some seconds. An
//! adapter is behind when a transcript has had some for too long and its
//! position did not move in that time.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;

use crate::commands::{parsed, NotSaid};

/// What `status --json` of an adapter says, as far as it is asked here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Status {
    running: bool,
    pass_error: Option<String>,
    transcripts: Vec<Transcript>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Transcript {
    file: String,
    offset: u64,
    unread: u64,
    error: Option<String>,
}

/// How an adapter stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stands {
    /// Everything on disk is captured, or will be in a moment.
    UpToDate,
    /// It does not get on: how many bytes wait, since when, and what it says.
    Behind {
        /// The bytes that wait.
        bytes: u64,
        /// Since when.
        since: DateTime<Utc>,
        /// Its own error, when it has one.
        why: Option<String>,
    },
    /// It does not run.
    Stopped,
}

/// Where an adapter's transcripts were when one of them last moved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watch {
    /// Each with bytes that wait: its position, and since when it is there.
    waiting: HashMap<String, (u64, DateTime<Utc>)>,
    /// Since when it reports an error.
    failing: Option<DateTime<Utc>>,
}

impl Watch {
    /// How the adapter stands by what it said at `now`; bytes that wait for
    /// `patience` are too late.
    ///
    /// # Errors
    ///
    /// [`NotSaid::Form`] when the answer is not whole.
    pub fn judge(
        &mut self,
        said: &str,
        now: DateTime<Utc>,
        patience: TimeDelta,
    ) -> Result<Stands, NotSaid> {
        let status: Status = parsed(said)?;
        if !status.running {
            *self = Self::default();
            return Ok(Stands::Stopped);
        }
        let mut waiting = HashMap::new();
        for transcript in status.transcripts.iter().filter(|t| t.unread > 0) {
            let before = self.waiting.get(&transcript.file);
            let at = before.filter(|(offset, _)| *offset == transcript.offset);
            let since = at.map_or(now, |(_, since)| *since);
            waiting.insert(transcript.file.clone(), (transcript.offset, since));
        }
        self.waiting = waiting;
        let errors = status.transcripts.iter().filter_map(|t| t.error.as_ref());
        let why = status
            .pass_error
            .as_ref()
            .or_else(|| errors.into_iter().next());
        self.failing = why.map(|_| self.failing.unwrap_or(now));
        let is_late = |since: &DateTime<Utc>| now - *since >= patience;
        let late = self
            .waiting
            .values()
            .map(|(_, since)| *since)
            .filter(is_late)
            .min();
        let Some(since) = self.failing.into_iter().chain(late).min() else {
            return Ok(Stands::UpToDate);
        };
        Ok(Stands::Behind {
            bytes: status.transcripts.iter().map(|t| t.unread).sum(),
            since,
            why: why.cloned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::at;

    fn said(
        running: bool,
        pass_error: Option<&str>,
        transcripts: &[(u64, u64, Option<&str>)],
    ) -> String {
        let transcripts: Vec<_> = transcripts
            .iter()
            .enumerate()
            .map(|(n, (offset, unread, error))| {
                serde_json::json!({ "file": format!("{n}.jsonl"), "conversation": "c", "lines": 1,
                    "offset": offset, "size": offset + unread, "unread": unread, "error": error })
            })
            .collect();
        serde_json::json!({ "running": running, "pid": 7, "pass_error": pass_error, "transcripts": transcripts }).to_string()
    }

    #[test]
    fn it_is_behind_only_when_bytes_wait_too_long_at_one_place() {
        let mut watch = Watch::default();
        let mut judge = |secs, offset, unread| {
            let said = said(true, None, &[(offset, unread, None), (5, 0, None)]);
            watch
                .judge(&said, at(secs), TimeDelta::seconds(120))
                .expect("an answer")
        };
        assert_eq!(judge(0, 10, 90), Stands::UpToDate);
        assert_eq!(judge(119, 10, 95), Stands::UpToDate);
        let behind = Stands::Behind {
            bytes: 99,
            since: at(0),
            why: None,
        };
        assert_eq!(judge(120, 10, 99), behind);
        assert_eq!(judge(121, 20, 89), Stands::UpToDate, "it moved");
        assert_eq!(judge(240, 20, 89), Stands::UpToDate);
        assert_eq!(judge(241, 20, 0), Stands::UpToDate);
        assert_eq!(judge(400, 20, 5), Stands::UpToDate, "new bytes wait anew");
    }

    #[test]
    fn an_error_it_reports_is_behind_at_once_and_since_the_first() {
        let mut watch = Watch::default();
        let patience = TimeDelta::seconds(120);
        let of = |text: String, watch: &mut Watch, secs| {
            watch.judge(&text, at(secs), patience).expect("an answer")
        };
        let pass = Stands::Behind {
            bytes: 0,
            since: at(0),
            why: Some("database: gone".into()),
        };
        assert_eq!(
            of(said(true, Some("database: gone"), &[]), &mut watch, 0),
            pass
        );
        let line = Stands::Behind {
            bytes: 3,
            since: at(0),
            why: Some("line: too long".into()),
        };
        assert_eq!(
            of(
                said(true, None, &[(1, 3, Some("line: too long"))]),
                &mut watch,
                5
            ),
            line
        );
        assert_eq!(
            of(said(true, None, &[(4, 0, None)]), &mut watch, 9),
            Stands::UpToDate
        );
    }

    #[test]
    fn one_that_does_not_run_is_stopped_and_half_an_answer_is_none() {
        let mut watch = Watch::default();
        let judged = watch.judge(&said(false, None, &[]), at(0), TimeDelta::seconds(1));
        assert_eq!(judged, Ok(Stands::Stopped));
        let whole = said(true, None, &[]);
        let half = whole.split_at(whole.len() / 2).0;
        assert_eq!(
            watch.judge(half, at(0), TimeDelta::seconds(1)),
            Err(NotSaid::Form)
        );
        assert_eq!(
            watch.judge("{}", at(0), TimeDelta::seconds(1)),
            Err(NotSaid::Form)
        );
    }
}
