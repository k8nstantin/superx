//! The last 24 hours as a clock: what each model wrote in every quarter hour,
//! the usual day behind it, and when the operator wrote and stopped an agent.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta, Timelike, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{CLOCK_SLOT, DAYS, HOURS, LAST_DAY};
use crate::days::Day;
use crate::labels;
use crate::say::{self, Amount, Size, Twice};
use crate::sums::Sum;
use crate::time::{last_days, middle};
use crate::today::{by_model, Page};
use crate::work::{Work, Worked};

/// The clock.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct DayClock {
    /// Where its hand stands: the minute on the wall, as a share of a day.
    pub now: f64,
    /// `12:00`.
    pub now_said: String,
    /// Tokens written in the last 24 hours.
    pub written: Amount,
    /// The same as so many usual days, that there is none yet, or that it is
    /// not known in one size.
    pub times: Twice,
    /// The models that wrote, the one that wrote the most first.
    pub models: Vec<ClockModel>,
    /// The quarter hours in which something was written, the oldest first.
    pub slots: Vec<ClockSlot>,
    /// How long a quarter hour is, as a share of a day.
    pub slot: f64,
    /// The tokens of a quarter hour in each of the 24 hours of the usual day.
    pub usual: Vec<Amount>,
    /// The operator's turns.
    pub turns: ClockTicks,
    /// How often the operator stopped an agent.
    pub stops: ClockTicks,
}

/// A model on the clock.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockModel {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// What it wrote.
    pub written: Amount,
}

/// A quarter hour.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockSlot {
    /// When it began, as a share of a day.
    pub at: f64,
    /// How old it is: 0 the oldest of the clock, 1 the newest.
    pub age: f64,
    /// `11:45 to 12:00 today`.
    pub when: String,
    /// What each model wrote in it, from the middle out.
    pub parts: Vec<ClockPart>,
}

/// What one model wrote in a quarter hour.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockPart {
    /// The model's name.
    pub model: String,
    /// Its colour.
    pub colour: String,
    /// The tokens, for the length of its piece of the bar.
    pub n: f64,
    /// `9.0k (1.8k in one size)`.
    pub said: String,
}

/// Moments of one kind.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockTicks {
    /// `120 turns`.
    pub said: String,
    /// What is counted.
    pub hover: String,
    /// What each of them is: `a turn of yours`.
    pub each: String,
    /// Each moment.
    pub ticks: Vec<ClockTick>,
}

/// One moment.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockTick {
    /// When, as a share of a day.
    pub at: f64,
    /// `14:05 today`.
    pub when: String,
}

pub(super) fn clock(page: &Page<'_, '_>) -> DayClock {
    let work = page.work;
    let from = work.now - LAST_DAY;
    let models = by_model(page, work.since(from));
    let turns = work.turns.iter().map(|turn| turn.at);
    let stops = work.sessions.iter().flat_map(|seen| &seen.facts.stops);
    DayClock {
        now: on_the_face(work, work.now),
        now_said: work.zone.wall(work.now).format("%H:%M").to_string(),
        written: work.amount(page.days.last.written),
        times: work.twice(|size| times(page, size)),
        slots: slots(work, from, &models),
        models: models
            .into_iter()
            .map(|(name, (colour, sum))| ClockModel {
                name,
                colour,
                written: work.amount(sum.written_both()),
            })
            .collect(),
        slot: CLOCK_SLOT.as_seconds_f64() / LAST_DAY.as_seconds_f64(),
        usual: usual(work),
        turns: ticks(work, turns, &TURNS),
        stops: ticks(work, stops.copied(), &STOPS),
    }
}

/// What the ticks of one kind are called.
struct Called {
    one: &'static str,
    more: &'static str,
    each: &'static str,
    hover: &'static str,
}

const TURNS: Called = Called {
    one: "turn",
    more: "turns",
    each: "a turn of yours",
    hover: "What you wrote to an agent in the last 24 hours",
};

const STOPS: Called = Called {
    one: "stop",
    more: "stops",
    each: "you stopped an agent",
    hover: "How often you stopped an agent in the last 24 hours. Claude Code says so in its lines; Antigravity does not.",
};

/// Where `at` stands on the face.
fn on_the_face(work: &Work<'_>, at: DateTime<Utc>) -> f64 {
    face(work.zone.offset(work.now), at)
}

/// The minute of the day `at` is in, as a share of a day, by a clock that is
/// `offset` from UTC. Every moment is placed by the clock of now: on a day the
/// clocks change, by its own the bars of one hour would lie on another's. By
/// the minute, so that an answer with nothing new in it stays the same one.
fn face(offset: FixedOffset, at: DateTime<Utc>) -> f64 {
    let wall = at.with_timezone(&offset);
    f64::from(wall.hour() * 60 + wall.minute()) / LAST_DAY.num_minutes() as f64
}

/// `2.5× your usual day`, in the size that is asked for.
fn times(page: &Page<'_, '_>, size: Size) -> String {
    let of = |day: &Day| match size {
        Size::Counted => Some(day.written.n as f64),
        // A day on which nothing was written is nothing in any size.
        Size::One => day.written.one.or((day.written.n == 0).then_some(0.0)),
    };
    let usual = page.days.usual(of).filter(|usual| *usual > 0.0);
    let is_there_one = || page.days.usual(|day| Some(day.written.n as f64)) > Some(0.0);
    match (of(&page.days.last), usual) {
        (Some(last), Some(usual)) => format!("{:.1}× your usual day", last / usual),
        // There is a usual day, but it or this one has no size.
        _ if is_there_one() => "not known in one size".to_string(),
        _ => "no usual day yet".to_string(),
    }
}

/// The quarter hours from `from` on in which something was written. In each
/// the models stand in one order, that of `models`.
fn slots(
    work: &Work<'_>,
    from: DateTime<Utc>,
    models: &[(String, (String, Sum))],
) -> Vec<ClockSlot> {
    let count = LAST_DAY.num_seconds() / CLOCK_SLOT.num_seconds();
    let place = |worked: &Worked<'_>| {
        let place = (worked.at() - from).num_seconds() / CLOCK_SLOT.num_seconds();
        // What was written at this very moment is of the newest one.
        place.min(count - 1)
    };
    let mut slots: BTreeMap<i64, HashMap<String, Sum>> = BTreeMap::new();
    for worked in work.since(from) {
        let model = labels::mind(work, &worked.mind).model;
        let slot = slots.entry(place(worked)).or_default();
        slot.entry(model).or_default().add(worked);
    }
    let slot = |(place, wrote): (i64, HashMap<String, Sum>)| {
        let begin = from + CLOCK_SLOT * i32::try_from(place).unwrap_or(i32::MAX);
        let begins = work.zone.wall(begin).format("%H:%M");
        let when = format!(
            "{begins} to {}",
            say::when(begin + CLOCK_SLOT, work.now, work.zone)
        );
        let parts = models.iter().filter_map(|(name, (colour, _))| {
            let written = wrote.get(name)?.written_both();
            let amount = work.amount(written);
            (written.n > 0).then(|| ClockPart {
                model: name.clone(),
                colour: colour.clone(),
                n: amount.n,
                said: format!("{}{}", amount.short, amount.beside()),
            })
        });
        ClockSlot {
            at: on_the_face(work, begin),
            age: place as f64 / (count - 1) as f64,
            parts: parts.collect(),
            when,
        }
    };
    let slots = slots.into_iter().map(slot);
    slots.filter(|slot| !slot.parts.is_empty()).collect()
}

/// For each hour of the day, the middle one of what was written in it on the
/// whole days before today, for a quarter of it.
fn usual(work: &Work<'_>) -> Vec<Amount> {
    let mut days = last_days(work.zone, work.now, DAYS);
    days.pop();
    let mut hours: HashMap<(NaiveDate, u32), u64> = HashMap::new();
    for worked in &work.replies {
        let wall = work.zone.wall(worked.at());
        *hours.entry((wall.date(), wall.hour())).or_default() += worked.reply.piece.tokens.written;
    }
    let quarter = CLOCK_SLOT.as_seconds_f64() / TimeDelta::hours(1).as_seconds_f64();
    let hour = |hour: u32| {
        let of = |day: &NaiveDate| hours.get(&(*day, hour)).copied().unwrap_or(0) as f64;
        let middle = middle(days.iter().map(of).collect()).unwrap_or(0.0);
        Amount::tokens(say::whole(middle * quarter))
    };
    (0..HOURS).map(hour).collect()
}

/// Those of `times` that are in the last 24 hours.
fn ticks(
    work: &Work<'_>,
    times: impl Iterator<Item = DateTime<Utc>>,
    called: &Called,
) -> ClockTicks {
    let from = work.now - LAST_DAY;
    let ticks: Vec<ClockTick> = times
        .filter(|at| from <= *at && *at <= work.now)
        .map(|at| ClockTick {
            at: on_the_face(work, at),
            when: say::when(at, work.now, work.zone),
        })
        .collect();
    ClockTicks {
        said: say::many(crate::len64(ticks.len()), called.one, called.more),
        hover: called.hover.to_string(),
        each: called.each.to_string(),
        ticks,
    }
}

#[cfg(test)]
#[path = "../tests/clock.rs"]
mod tests;
