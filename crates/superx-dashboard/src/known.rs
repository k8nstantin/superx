//! What a source outside said last, and when it is asked again.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};

use crate::waits::{wait_after, Ended, Pace};

/// What a source said, when it did, and since when it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known<T> {
    /// What it said last, and when.
    pub said: Option<(T, DateTime<Utc>)>,
    /// Since when it fails, and why it did last.
    pub failing: Option<(DateTime<Utc>, String)>,
    wait: Option<Duration>,
    due: Option<DateTime<Utc>>,
}

impl<T> Default for Known<T> {
    fn default() -> Self {
        Self {
            said: None,
            failing: None,
            wait: None,
            due: None,
        }
    }
}

impl<T> Known<T> {
    /// What it said last; none when it never said anything.
    #[must_use]
    pub fn last(&self) -> Option<&T> {
        self.said.as_ref().map(|(said, _)| said)
    }

    /// Whether it is to be asked at `now`.
    #[must_use]
    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.due.is_none_or(|due| due <= now)
    }

    /// Takes what it said at `now`. The wait until it is asked again, when it
    /// failed: twice the one before.
    pub fn take(
        &mut self,
        said: Result<T, String>,
        now: DateTime<Utc>,
        pace: Pace,
    ) -> Option<Duration> {
        let ended = match said {
            Ok(said) => {
                self.said = Some((said, now));
                self.failing = None;
                Ended::Done
            }
            Err(why) => {
                let since = self.failing.as_ref().map_or(now, |(since, _)| *since);
                self.failing = Some((since, why));
                Ended::Failed
            }
        };
        let wait = wait_after(ended, self.wait, pace);
        self.wait = (ended == Ended::Failed).then_some(wait);
        self.due = Some(now + TimeDelta::from_std(wait).unwrap_or(TimeDelta::MAX / 4));
        self.wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::{at, secs};

    #[test]
    fn what_fails_is_asked_ever_more_rarely_and_keeps_what_it_said_before() {
        let pace = Pace {
            every: secs(60),
            with_more: Duration::ZERO,
            most: secs(300),
        };
        let mut now = at(0);
        let mut known = Known::default();
        assert!(known.is_due(now));
        assert_eq!(known.take(Ok(7), now, pace), None);
        let said = now;
        now += TimeDelta::seconds(60);
        let since = now;
        for wanted in [60, 120, 240, 300, 300].map(secs) {
            assert!(known.is_due(now) && !known.is_due(now - TimeDelta::seconds(1)));
            let wait = known.take(Err("gone".into()), now, pace);
            assert_eq!(wait, Some(wanted));
            now += wanted;
        }
        assert_eq!(known.said, Some((7, said)));
        assert_eq!(known.failing, Some((since, "gone".to_string())));
        assert_eq!(known.take(Ok(8), now, pace), None);
        assert_eq!((known.last(), &known.failing), (Some(&8), &None));
        assert_eq!(
            known.take(Err("again".into()), now, pace),
            Some(pace.every),
            "a success ends the waiting"
        );
    }
}
