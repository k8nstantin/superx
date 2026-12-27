//! The measures of a day, or of any other span: the operator's time and turns,
//! the agents' time and work, and what landed.

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

use crate::board::{DAYS, LAST_DAY, LEAST_OF_YOURS, LEAST_TURNS, SLOT};
use crate::ground::Ground;
use crate::sums::{share, Both, Sum};
use crate::time::{last_days, middle, sittings};
use crate::work::Work;

/// What happened from one moment to another.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Day {
    /// How long the operator was there.
    pub yours: TimeDelta,
    /// The longest sitting.
    pub longest: TimeDelta,
    /// How long agents worked, those at the same time each for itself.
    pub agents: TimeDelta,
    /// The operator's turns.
    pub turns: u64,
    /// How often the operator stopped an agent.
    pub stops: u64,
    /// How long models and commands worked.
    pub work: TimeDelta,
    /// The operator's landings.
    pub landings: u64,
    /// Those that only took out another.
    pub takers: u64,
    /// Lines that landed and stayed; none when nothing landed.
    pub stayed: Option<i64>,
    /// Tokens written.
    pub written: Both,
}

impl Day {
    /// What happened from `from` on and before `to`.
    #[must_use]
    pub fn of(
        work: &Work<'_>,
        grounds: &[Ground<'_>],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Self {
        let is_in = |at: DateTime<Utc>| from <= at && at < to;
        let turns = work
            .turns
            .iter()
            .map(|turn| turn.at)
            .filter(|at| is_in(*at));
        let turns: Vec<DateTime<Utc>> = turns.collect();
        let count = crate::len64(turns.len());
        let tail = work.params.sitting_tail;
        let sat = sittings(turns, work.params.sitting);
        let sat: Vec<TimeDelta> = sat
            .iter()
            .map(|(first, last)| *last - *first + tail)
            .collect();
        let replies = || work.replies.iter().filter(|worked| is_in(worked.at()));
        let slot = |at: DateTime<Utc>| at.timestamp().div_euclid(SLOT.num_seconds());
        let slots: BTreeSet<_> = replies()
            .map(|worked| (worked.session, slot(worked.at())))
            .collect();
        let stops = work.sessions.iter().flat_map(|seen| &seen.facts.stops);
        let landings = grounds.iter().flat_map(Ground::own_landings);
        let landings: Vec<_> = landings.filter(|landing| is_in(landing.at)).collect();
        let stayed = landings.iter().map(|landing| landing.stayed()).sum();
        let sum = Sum::of(replies());
        Self {
            yours: sat.iter().sum(),
            longest: sat.iter().max().copied().unwrap_or(TimeDelta::zero()),
            agents: slots.iter().map(|_| SLOT).sum(),
            turns: count,
            stops: crate::len64(stops.filter(|at| is_in(**at)).count()),
            work: sum.working_time(),
            written: sum.written_both(),
            landings: crate::len64(landings.len()),
            takers: crate::len64(landings.iter().filter(|landing| landing.takes_out).count()),
            stayed: (!landings.is_empty()).then_some(stayed),
        }
    }

    /// Agent hours for each hour of the operator's; none for a day with too
    /// little of the operator's time.
    #[must_use]
    pub fn for_each_of_yours(&self) -> Option<f64> {
        let yours = Some(self.yours).filter(|yours| *yours >= LEAST_OF_YOURS)?;
        share(self.agents.as_seconds_f64(), yours.as_seconds_f64())
    }

    /// Seconds of work for each turn; none for a day with few turns.
    #[must_use]
    pub fn work_for_a_turn(&self) -> Option<f64> {
        share(self.work.as_seconds_f64(), self.enough_turns()?)
    }

    /// Stops for a hundred turns; none for a day with few turns.
    #[must_use]
    pub fn stops_for_a_hundred(&self) -> Option<f64> {
        share(self.stops as f64 * 100.0, self.enough_turns()?)
    }

    fn enough_turns(&self) -> Option<f64> {
        (self.turns >= LEAST_TURNS).then_some(self.turns as f64)
    }

    /// The lines that stayed for a million tokens written, the tokens as
    /// counted and in one size; none for a span with under `least` written.
    #[must_use]
    pub fn lines_for_a_million(&self, least: u64) -> Option<(f64, Option<f64>)> {
        if self.written.n < least.max(1) {
            return None;
        }
        let lines = self.stayed.unwrap_or(0) as f64;
        let of = |tokens: f64| lines / tokens * 1e6;
        let one = self.written.one.filter(|one| *one > 0.0);
        Some((of(self.written.n as f64), one.map(of)))
    }
}

/// The last 24 hours, and each day of the longest span.
#[derive(Debug, Clone, PartialEq)]
pub struct Days {
    /// The last 24 hours.
    pub last: Day,
    /// Each day, the oldest first; the last is today.
    pub each: Vec<(NaiveDate, Day)>,
}

impl Days {
    /// The days that end at the moment of `work`.
    #[must_use]
    pub fn of(work: &Work<'_>, grounds: &[Ground<'_>]) -> Self {
        let to = work.now + TimeDelta::seconds(1);
        let day = |day: NaiveDate| {
            let next = day.succ_opt().unwrap_or(day);
            let (from, to) = (work.zone.start_of(day), work.zone.start_of(next));
            (day, Day::of(work, grounds, from, to))
        };
        let each = last_days(work.zone, work.now, DAYS).into_iter();
        Self {
            last: Day::of(work, grounds, work.now - LAST_DAY, to),
            each: each.map(day).collect(),
        }
    }

    /// The usual day of a measure: its middle value over the whole days
    /// before today that have one.
    #[must_use]
    pub fn usual(&self, of: impl Fn(&Day) -> Option<f64>) -> Option<f64> {
        let before = self.each.split_last().map_or(&[][..], |(_, before)| before);
        middle(before.iter().filter_map(|(_, day)| of(day)).collect())
    }
}

/// Where the bars of a measure stop: four times its usual day, rounded up to
/// one figure.
#[must_use]
pub fn stop_at(usual: f64) -> Option<f64> {
    let four = usual * 4.0;
    let figure = 10_f64.powf(four.log10().floor());
    (four > 0.0).then(|| (four / figure).ceil() * figure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Fact;
    use crate::made::{asked, at, done, Made};

    #[test]
    fn a_day_of_two_sittings_and_two_agents_worked_out_by_hand() {
        let mut made = Made::new();
        for turn in 0..6 {
            made.turn("one", turn * 600, "go");
        }
        for turn in 0..4 {
            made.turn("two", 5_400 + turn * 60, "go");
        }
        made.reply("one", ("r1", 10), |_| {});
        made.call("one", "c1", asked("r1", 10, "make"), Some(done(70)));
        made.reply("one", ("r2", 595), |piece| piece.helper = Some("h".into()));
        made.reply("one", ("r3", 601), |_| {});
        made.reply("two", ("r4", 602), |_| {});
        made.say("one", 700, vec![Fact::Stopped(at(700))]);
        let work = made.work(6_000);
        let day = Day::of(&work, &[], at(0), at(86_400));
        // 0 to 3,000 s, and 5,400 to 5,580 s, five minutes more for each.
        assert_eq!(day.yours, TimeDelta::seconds(3_300 + 480));
        assert_eq!(day.longest, TimeDelta::seconds(3_300));
        // One's slots 0 and 1, two's slot 1.
        assert_eq!(day.agents, TimeDelta::minutes(30));
        assert_eq!(
            (day.turns, day.stops, day.landings, day.stayed),
            (10, 1, 0, None)
        );
        // r1 10 s and its command 60 s, r3 1 s after the turn at 600.
        assert_eq!(day.work, TimeDelta::seconds(71));
        assert_eq!(day.work_for_a_turn(), Some(7.1));
        assert_eq!(day.stops_for_a_hundred(), Some(10.0));
        assert_eq!(day.for_each_of_yours(), Some(1800.0 / 3780.0));
        let nine = Day::of(&work, &[], at(1), at(86_400));
        assert_eq!(
            (
                nine.turns,
                nine.work_for_a_turn(),
                nine.stops_for_a_hundred()
            ),
            (9, None, None)
        );
        let little = Day::of(&work, &[], at(5_400), at(6_000));
        assert_eq!(
            (little.yours, little.for_each_of_yours()),
            (TimeDelta::seconds(480), None)
        );
        assert_eq!(Day::of(&work, &[], at(90_000), at(90_001)), Day::default());
    }
}
