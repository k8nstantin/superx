//! Every wait of every loop: a function of what is given, with no clock.

use std::time::Duration;

/// How one turn of a loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It moved on, and there is more to read.
    WithMore,
    /// It did what there was to do.
    Done,
    /// It failed.
    Failed,
}

/// The waits of one loop, or of one thing a loop looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Between two turns.
    pub every: Duration,
    /// While there is more to read.
    pub with_more: Duration,
    /// The longest after a failure.
    pub most: Duration,
}

/// The wait after a turn. `before` is the wait after the turn before, when that
/// one failed. Only with more to read may it be nothing; what keeps failing
/// waits twice as long each time, up to the most.
#[must_use]
pub fn wait_after(ended: Ended, before: Option<Duration>, pace: Pace) -> Duration {
    match ended {
        Ended::WithMore => pace.with_more,
        Ended::Done => pace.every,
        Ended::Failed => {
            let grown = before.map_or(pace.every, |wait| wait.saturating_mul(2));
            grown.min(pace.most.max(pace.every))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pace(every: u64) -> Pace {
        Pace {
            every: Duration::from_secs(every),
            with_more: Duration::ZERO,
            most: crate::made::secs(300),
        }
    }

    #[test]
    fn the_wait_after_every_way_a_turn_can_end() {
        assert_eq!(wait_after(Ended::WithMore, None, pace(2)), Duration::ZERO);
        for ended in [Ended::Done, Ended::Failed] {
            assert_eq!(wait_after(ended, None, pace(2)).as_secs(), 2, "{ended:?}");
        }
        let long = Some(pace(80).every);
        assert_eq!(
            wait_after(Ended::Done, long, pace(2)).as_secs(),
            2,
            "a success ends the waiting"
        );
    }

    #[test]
    fn what_keeps_failing_waits_twice_as_long_up_to_the_most() {
        let mut before = None;
        let mut waits = Vec::new();
        for _ in 0..11 {
            let wait = wait_after(Ended::Failed, before, pace(2));
            waits.push(wait.as_secs());
            before = Some(wait);
        }
        assert_eq!(waits, [2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        let slow = wait_after(Ended::Failed, None, pace(600));
        assert_eq!(slow.as_secs(), 600, "never sooner than its own time");
    }
}
