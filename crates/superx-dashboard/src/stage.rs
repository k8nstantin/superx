//! Where a task stands, by what became of its work.

use chrono::{DateTime, Utc};

use crate::say::{when, Clock};
use crate::states::State;

/// Where a task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// All its landings were taken out, and it was worked on since.
    StartedOver,
    /// All its landings were taken out.
    TakenOut,
    /// Its pull request is open and nobody works on it.
    WaitingForYou,
    /// Its pull request is open and it is worked on.
    InReview,
    /// It landed, and is worked on since.
    LandedStillGoing,
    /// It landed.
    Finished,
    /// Its pull request was closed and not merged.
    Closed,
    /// It is worked on.
    InWork,
    /// It is not, and nothing came of it.
    Left,
}

impl Stage {
    /// Its words on the pages.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::StartedOver => "Started over",
            Self::TakenOut => "Taken out",
            Self::WaitingForYou => "Waiting for you",
            Self::InReview => "In review",
            Self::LandedStillGoing => "Landed, still going",
            Self::Finished => "Finished",
            Self::Closed => "Closed",
            Self::InWork => "In work",
            Self::Left => "Left",
        }
    }
}

/// What a stage is told by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Standing {
    /// When each of its landings came, the oldest first, and when it was taken
    /// out again.
    pub landed: Vec<(DateTime<Utc>, Option<DateTime<Utc>>)>,
    /// Its first and its last reply.
    pub worked: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// The best state of the sessions that are on it now; none when none is.
    pub state: Option<State>,
    /// Since when a pull request is open that is no draft.
    pub open: Option<DateTime<Utc>>,
    /// When its newest pull request was closed without a merge.
    pub closed: Option<DateTime<Utc>>,
}

impl Standing {
    /// When its last landing was taken out, if none is left.
    fn all_out(&self) -> Option<DateTime<Utc>> {
        let out: Option<Vec<DateTime<Utc>>> = self.landed.iter().map(|(_, out)| *out).collect();
        out?.into_iter().max()
    }

    /// Whether a reply came after `at`.
    fn worked_after(&self, at: DateTime<Utc>) -> bool {
        self.worked.is_some_and(|(_, last)| last > at)
    }

    /// The stage: the first that applies.
    #[must_use]
    pub fn stage(&self) -> Stage {
        let runs = self.state == Some(State::Running);
        let goes_on = matches!(self.state, Some(State::Running | State::Paused));
        if let Some(out) = self.all_out() {
            return if self.worked_after(out) {
                Stage::StartedOver
            } else {
                Stage::TakenOut
            };
        }
        if self.open.is_some() {
            return if runs {
                Stage::InReview
            } else {
                Stage::WaitingForYou
            };
        }
        if let Some((last, _)) = self.landed.last() {
            return if goes_on && self.worked_after(*last) {
                Stage::LandedStillGoing
            } else {
                Stage::Finished
            };
        }
        if self.closed.is_some() {
            Stage::Closed
        } else if goes_on {
            Stage::InWork
        } else {
            Stage::Left
        }
    }

    /// When it came to its stage, in words.
    #[must_use]
    pub fn since(&self, clock: Clock) -> String {
        let say = |at: Option<DateTime<Utc>>, what: &str| {
            at.map_or_else(String::new, |at| {
                format!("{what} {}", when(at, clock.now, clock.zone))
            })
        };
        let last = self.landed.last().map(|(at, _)| *at);
        match self.stage() {
            Stage::StartedOver | Stage::TakenOut => {
                let is_today =
                    |at: &DateTime<Utc>| clock.zone.day(*at) == clock.zone.day(clock.now);
                match last.zip(self.all_out()) {
                    // Both of today: the times alone say it.
                    Some((landed, out)) if is_today(&landed) && is_today(&out) => {
                        let time = |at| clock.zone.wall(at).format("%H:%M").to_string();
                        format!("Landed {}, taken out {}", time(landed), time(out))
                    }
                    _ => format!(
                        "{}, {}",
                        say(last, "Landed"),
                        say(self.all_out(), "taken out")
                    ),
                }
            }
            Stage::LandedStillGoing | Stage::Finished if self.landed.len() > 1 => {
                format!("{} landings, {}", self.landed.len(), say(last, "the last"))
            }
            Stage::LandedStillGoing | Stage::Finished => say(last, "Landed"),
            Stage::WaitingForYou | Stage::InReview => say(self.open, "Open since"),
            Stage::Closed => say(self.closed, "Closed"),
            Stage::InWork => say(self.worked.map(|(at, _)| at), "Since"),
            Stage::Left => say(self.worked.map(|(_, at)| at), "Last worked on"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::{at, zone, DAY};

    fn is(change: impl Fn(&mut Standing)) -> (Stage, String) {
        let mut standing = Standing::default();
        change(&mut standing);
        let clock = Clock {
            now: at(0),
            zone: zone(),
        };
        (standing.stage(), standing.since(clock))
    }

    fn worked(standing: &mut Standing, last: i64, state: State) {
        standing.worked = Some((at(-3 * DAY), at(last)));
        standing.state = Some(state);
    }

    /// Landed at 11:45 and taken out at 11:50, a pull request still open.
    fn out(last: i64, state: State) -> (Stage, String) {
        is(|standing| {
            standing.landed = vec![(at(-900), Some(at(-600)))];
            standing.open = Some(at(-DAY));
            worked(standing, last, state);
        })
    }

    /// Landed twice, the first taken out, the last at 11:50.
    fn landed(last: i64, state: State) -> (Stage, String) {
        is(|standing| {
            standing.landed = vec![(at(-DAY), Some(at(-900))), (at(-600), None)];
            worked(standing, last, state);
        })
    }

    #[test]
    fn work_that_was_taken_out_was_started_over_or_not() {
        let words = "Landed 11:45, taken out 11:50".to_string();
        assert_eq!(out(-599, State::Ended), (Stage::StartedOver, words.clone()));
        assert_eq!(out(-600, State::Running), (Stage::TakenOut, words));
    }

    #[test]
    fn work_that_landed_goes_on_or_is_finished() {
        let words = "2 landings, the last 11:50 today".to_string();
        assert_eq!(
            landed(-599, State::Paused),
            (Stage::LandedStillGoing, words)
        );
        assert_eq!(landed(-600, State::Running).0, Stage::Finished);
        assert_eq!(landed(-599, State::Ended).0, Stage::Finished);
        let once = is(|standing| standing.landed = vec![(at(-60), None)]);
        assert_eq!(once, (Stage::Finished, "Landed 11:59 today".into()));
    }

    #[test]
    fn an_open_pull_request_waits_when_nobody_works_on_it() {
        let open = |state, opened, has_landed: bool| {
            is(|standing| {
                standing.landed = has_landed.then_some((at(-600), None)).into_iter().collect();
                standing.open = Some(at(opened));
                worked(standing, -1, state);
            })
        };
        assert_eq!(
            open(State::Paused, -2 * DAY, true),
            (Stage::WaitingForYou, "Open since 24 December".into())
        );
        assert_eq!(
            open(State::Running, -DAY, false),
            (Stage::InReview, "Open since 12:00 yesterday".into())
        );
    }

    #[test]
    fn work_of_which_nothing_came_is_closed_goes_on_or_was_left() {
        let closed = is(|standing| {
            standing.closed = Some(at(-60));
            worked(standing, -1, State::Running);
        });
        assert_eq!(closed, (Stage::Closed, "Closed 11:59 today".into()));
        assert_eq!(
            is(|standing| worked(standing, -1, State::Paused)),
            (Stage::InWork, "Since 23 December".into())
        );
        assert_eq!(
            is(|standing| worked(standing, -1, State::Ended)),
            (Stage::Left, "Last worked on 11:59 today".into())
        );
    }
}
