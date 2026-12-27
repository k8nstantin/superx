//! Whether a session runs, is paused or has ended: by the time now and what
//! its lines say.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

/// What a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It works.
    Running,
    /// It waits, for the operator or for nothing.
    Paused,
    /// Nothing for a long time.
    Ended,
}

/// What the last lines of a session say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Last {
    /// When the last one was written.
    pub at: DateTime<Utc>,
    /// Whether the last reply handed over to the operator, and nothing was
    /// said to the agent since.
    pub turn_ended: bool,
    /// Whether a call that asks the operator has no answer yet.
    pub asks: bool,
    /// Whether any other call has no result yet.
    pub works: bool,
}

/// After how long without a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quiet {
    /// A session is no longer taken to run.
    pub paused: TimeDelta,
    /// A session has ended.
    pub ended: TimeDelta,
}

/// The state of a session at `now`.
#[must_use]
pub fn state(last: Last, now: DateTime<Utc>, quiet: Quiet) -> State {
    let since = now - last.at;
    if since >= quiet.ended {
        State::Ended
    } else if last.turn_ended || last.asks {
        State::Paused
    } else if last.works || since < quiet.paused {
        State::Running
    } else {
        State::Paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Quiet = Quiet {
        paused: TimeDelta::seconds(300),
        ended: TimeDelta::seconds(3600),
    };

    fn after(secs: i64, change: fn(&mut Last)) -> State {
        let at = crate::made::at(0);
        let mut last = Last {
            at,
            turn_ended: false,
            asks: false,
            works: false,
        };
        change(&mut last);
        state(last, at + TimeDelta::seconds(secs), QUIET)
    }

    #[test]
    fn each_state_at_its_limits_one_second_before_and_after() {
        let quiet = |_: &mut Last| {};
        assert_eq!(after(299, quiet), State::Running);
        assert_eq!(after(300, quiet), State::Paused);
        assert_eq!(after(3599, quiet), State::Paused);
        assert_eq!(after(3600, quiet), State::Ended);
        assert_eq!(after(3599, |last| last.works = true), State::Running);
        assert_eq!(after(3600, |last| last.works = true), State::Ended);
        assert_eq!(after(0, |last| last.turn_ended = true), State::Paused);
        assert_eq!(after(3600, |last| last.turn_ended = true), State::Ended);
        assert_eq!(after(0, |last| last.asks = true), State::Paused);
        assert_eq!(after(3600, |last| last.asks = true), State::Ended);
    }

    #[test]
    fn one_that_asks_the_operator_is_paused_whatever_else_it_does() {
        let both = |last: &mut Last| {
            last.asks = true;
            last.works = true;
        };
        assert_eq!(after(1, both), State::Paused);
    }
}
