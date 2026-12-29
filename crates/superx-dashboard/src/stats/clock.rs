//! The range on the face of a clock of 24 hours: what each model wrote in every
//! quarter hour of the day, the days of a long range one on the other, the
//! usual day behind it, and when the operator wrote and stopped an agent.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta, Timelike, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{CLOCK_SLOT, DAYS, HOURS, LAST_DAY};
use crate::labels;
use crate::range::Range;
use crate::say::{self, Amount, Size, Twice};
use crate::sums::{Both, Sum};
use crate::time::{last_days, middle};
use crate::today::{by_model, Page};
use crate::work::Work;

use super::steps::Span;

/// The clock.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct DayClock {
    /// Where its hand stands: the minute on the wall, as a share of a day.
    pub now: f64,
    /// `12:00`.
    pub now_said: String,
    /// The range, short: `24H`.
    pub range: String,
    /// The range in words: `last 24 hours`.
    pub said: String,
    /// How many days lie one on the other; 1 for a range of a day or less.
    pub days: f64,
    /// Tokens written in the range.
    pub written: Amount,
    /// The same, or of a longer range a day of it, as so many usual days; that
    /// there is none yet, or that it is not known in one size.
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
    /// How old it is: 0 a day, 1 the newest. All are 1 where days lie one on
    /// the other.
    pub age: f64,
    /// `11:45 to 12:00 today`; `11:45 to 12:00, last 7 days`.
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
    /// Each moment; where days lie one on the other, each quarter hour that
    /// has one.
    pub ticks: Vec<ClockTick>,
}

/// One moment.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ClockTick {
    /// When, as a share of a day.
    pub at: f64,
    /// `14:05 today`; `14:00 to 14:15, last 7 days`.
    pub when: String,
    /// What it is: `a turn of yours`, `14 turns`.
    pub said: String,
    /// How many it stands for, as a share of the most one stands for.
    pub part: f64,
}

/// The quarter hours of a range, and where each stands on the face.
struct Face<'w, 'a> {
    work: &'w Work<'a>,
    /// The range in words.
    said: String,
    from: DateTime<Utc>,
    /// How many days, whole ones, the range is parted into, back from now.
    laps: i32,
    /// How many quarter hours a day has.
    slots: i64,
}

impl<'w, 'a> Face<'w, 'a> {
    fn of(span: &Span<'w, 'a>, range: Range) -> Self {
        let work = span.work;
        let laps = (work.now - span.from).num_seconds() as f64 / LAST_DAY.as_seconds_f64();
        Self {
            work,
            said: range.said(work),
            from: span.from,
            laps: i32::try_from(say::whole(laps.ceil()))
                .unwrap_or(i32::MAX)
                .max(1),
            slots: LAST_DAY.num_seconds() / CLOCK_SLOT.num_seconds(),
        }
    }

    /// Whether days lie one on the other.
    fn is_long(&self) -> bool {
        self.laps > 1
    }

    /// How many days the range is long, at least one.
    fn days(&self) -> f64 {
        ((self.work.now - self.from).as_seconds_f64() / LAST_DAY.as_seconds_f64()).max(1.0)
    }

    /// Which quarter hour of the day before now, or of one of the days before
    /// that, `at` is in.
    fn slot(&self, at: DateTime<Utc>) -> i64 {
        let first = self.work.now - LAST_DAY * self.laps;
        let slot = (at - first).num_seconds() / CLOCK_SLOT.num_seconds();
        // What was written at this very moment is of the newest one.
        slot.min(self.slots * i64::from(self.laps) - 1) % self.slots
    }

    /// When the quarter hour `slot` began, the last time.
    fn begin(&self, slot: i64) -> DateTime<Utc> {
        self.work.now - LAST_DAY + CLOCK_SLOT * i32::try_from(slot).unwrap_or(i32::MAX)
    }

    /// The quarter hour `slot` in words.
    fn when(&self, slot: i64) -> String {
        let work = self.work;
        let wall = |at| work.zone.wall(at).format("%H:%M");
        let (begin, end) = (self.begin(slot), self.begin(slot) + CLOCK_SLOT);
        if self.is_long() {
            return format!("{} to {}, {}", wall(begin), wall(end), self.said);
        }
        let end = say::when(end, work.now, work.zone);
        format!("{} to {end}", wall(begin))
    }
}

/// The clock of `span`, which is `range`.
pub(super) fn clock(page: &Page<'_, '_>, span: &Span<'_, '_>, range: Range) -> DayClock {
    let work = page.work;
    let face = Face::of(span, range);
    let models = by_model(page, span.replies.iter().map(|(_, worked)| *worked));
    let mut sum = Sum::default();
    models.iter().for_each(|(_, (_, of))| sum.join(of));
    let written = sum.written_both();
    let turns = work.turns.iter().map(|turn| turn.at);
    let stops = work.sessions.iter().flat_map(|seen| &seen.facts.stops);
    DayClock {
        now: on_the_face(work, work.now),
        now_said: work.zone.wall(work.now).format("%H:%M").to_string(),
        range: range.name().to_uppercase(),
        said: face.said.clone(),
        days: face.days(),
        written: work.amount(written),
        times: work.twice(|size| times(page, (written, face.days()), size)),
        slots: slots(span, &face, &models),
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
        turns: ticks(&face, turns, &TURNS),
        stops: ticks(&face, stops.copied(), &STOPS),
    }
}

/// What the ticks of one kind are called.
struct Called {
    one: &'static str,
    more: &'static str,
    each: &'static str,
    hover: &'static str,
    note: &'static str,
}

const TURNS: Called = Called {
    one: "turn",
    more: "turns",
    each: "a turn of yours",
    hover: "What you wrote to an agent",
    note: "",
};

const STOPS: Called = Called {
    one: "stop",
    more: "stops",
    each: "you stopped an agent",
    hover: "How often you stopped an agent",
    note: ". Claude Code says so in its lines; Antigravity does not.",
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

/// `2.5× your usual day`, of what was written in so many days, in the size
/// that is asked for.
fn times(page: &Page<'_, '_>, (written, days): (Both, f64), size: Size) -> String {
    let of = |written: &Both| match size {
        Size::Counted => Some(written.n as f64),
        // A day on which nothing was written is nothing in any size.
        Size::One => written.one.or((written.n == 0).then_some(0.0)),
    };
    let usual = page.days.usual(|day| of(&day.written));
    let is_there_one = || page.days.usual(|day| Some(day.written.n as f64)) > Some(0.0);
    match (of(&written), usual.filter(|usual| *usual > 0.0)) {
        (Some(written), Some(usual)) => format!("{:.1}× your usual day", written / days / usual),
        // There is a usual day, but it or what was written has no size.
        _ if is_there_one() => "not known in one size".to_string(),
        _ => "no usual day yet".to_string(),
    }
}

/// The quarter hours in which something was written. In each the models stand
/// in one order, that of `models`.
fn slots(
    span: &Span<'_, '_>,
    face: &Face<'_, '_>,
    models: &[(String, (String, Sum))],
) -> Vec<ClockSlot> {
    let work = span.work;
    let mut slots: BTreeMap<i64, HashMap<String, Sum>> = BTreeMap::new();
    for (_, worked) in &span.replies {
        let model = labels::mind(work, &worked.mind).model;
        let slot = slots.entry(face.slot(worked.at())).or_default();
        slot.entry(model).or_default().add(worked);
    }
    let slot = |(slot, wrote): (i64, HashMap<String, Sum>)| {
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
        let age = slot as f64 / (face.slots - 1) as f64;
        ClockSlot {
            at: on_the_face(work, face.begin(slot)),
            age: if face.is_long() { 1.0 } else { age },
            when: face.when(slot),
            parts: parts.collect(),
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

/// Those of `times` that are in the range.
fn ticks(
    face: &Face<'_, '_>,
    times: impl Iterator<Item = DateTime<Utc>>,
    called: &Called,
) -> ClockTicks {
    let work = face.work;
    let times: Vec<DateTime<Utc>> = times
        .filter(|at| face.from <= *at && *at <= work.now)
        .collect();
    let each = |at: &DateTime<Utc>| ClockTick {
        at: on_the_face(work, *at),
        when: say::when(*at, work.now, work.zone),
        said: called.each.to_string(),
        part: 1.0,
    };
    ClockTicks {
        said: say::many(crate::len64(times.len()), called.one, called.more),
        hover: format!("{}, {}{}", called.hover, face.said, called.note),
        ticks: if face.is_long() {
            together(face, &times, called)
        } else {
            times.iter().map(each).collect()
        },
    }
}

/// One tick for each quarter hour of the day that has any of `times`, in the
/// middle of it.
fn together(face: &Face<'_, '_>, times: &[DateTime<Utc>], called: &Called) -> Vec<ClockTick> {
    let mut slots: BTreeMap<i64, u64> = BTreeMap::new();
    for at in times {
        *slots.entry(face.slot(*at)).or_default() += 1;
    }
    let most = slots.values().max().copied().unwrap_or(1) as f64;
    let tick = |(slot, n): (i64, u64)| ClockTick {
        at: on_the_face(face.work, face.begin(slot) + CLOCK_SLOT / 2),
        when: face.when(slot),
        said: say::many(n, called.one, called.more),
        part: n as f64 / most,
    };
    slots.into_iter().map(tick).collect()
}

#[cfg(test)]
#[path = "../tests/clock.rs"]
mod tests;
