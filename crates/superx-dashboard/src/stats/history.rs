//! The section History: all the program holds, by day, by hour of the week, by
//! model and by agent, and the last hour minute by minute.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike as _, NaiveDate, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::labels;
use crate::rows::Rows;
use crate::say::Amount;
use crate::sums::Both;
use crate::work::Work;

use super::fleet::agent_name;
use super::Num;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct History {
    /// Since which day the program holds rows.
    pub since: String,
    /// The rows of each day, the oldest first.
    pub days: Vec<Day>,
    /// The rows of each hour of each weekday, from Sunday.
    pub week: Vec<Vec<Num>>,
    /// Tokens written by each model.
    pub models: Vec<Model>,
    /// The messages of each agent.
    pub agents: Vec<super::Named>,
    /// The last hour.
    pub minutes: Vec<Minute>,
}

/// The rows of one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Day {
    /// `27 December`.
    pub name: String,
    /// `Dec` on the first day of a month, and on the first of all.
    pub month: Option<String>,
    /// Which day of the week, from Sunday, 0.
    pub weekday: u32,
    /// Its rows.
    pub rows: Num,
}

/// What a model wrote.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Model {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// Tokens.
    pub written: Amount,
}

/// The messages of one minute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Minute {
    /// `14:05`.
    pub name: String,
    /// How many.
    pub n: Num,
}

/// The minutes of the last hour.
const MINUTES: i64 = 60;

/// The section, of all that is held.
#[must_use]
pub fn history(work: &Work<'_>, rows: &Rows) -> History {
    let mut days: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut week = vec![vec![Num(0); 24]; 7];
    for (at, _, n) in rows.kinds().filter(|(at, ..)| *at >= work.from) {
        let wall = work.zone.wall(at);
        *days.entry(wall.date()).or_default() += n;
        let day = usize::try_from(wall.weekday().num_days_from_sunday());
        let hour = usize::try_from(work.zone.hour(at));
        let (Ok(day), Ok(hour)) = (day, hour) else {
            continue;
        };
        let cell = week.get_mut(day).and_then(|day| day.get_mut(hour));
        if let Some(cell) = cell {
            cell.0 += n;
        }
    }
    let first = work.zone.day(work.from);
    let all = first
        .iter_days()
        .take_while(|day| *day <= work.zone.day(work.now));
    let day = |day: NaiveDate| Day {
        name: day.format("%-d %B").to_string(),
        month: (day == first || day.day() == 1).then(|| day.format("%b").to_string()),
        weekday: day.weekday().num_days_from_sunday(),
        rows: Num(days.get(&day).copied().unwrap_or(0)),
    };
    History {
        since: first.format("%-d %B").to_string(),
        days: all.map(day).collect(),
        week,
        models: models(work),
        agents: agents(work, rows),
        minutes: minutes(work),
    }
}

fn models(work: &Work<'_>) -> Vec<Model> {
    let mut models: BTreeMap<(String, String), Both> = BTreeMap::new();
    for worked in work.since(work.from) {
        let label = labels::mind(work, &worked.mind);
        let sum = models.entry((label.model, label.colour)).or_default();
        sum.add(worked.reply.piece.tokens.written, worked.scale);
    }
    let mut models: Vec<_> = models.into_iter().collect();
    models.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.n));
    let model = |((name, colour), sum)| Model {
        name,
        colour,
        written: work.amount(sum),
    };
    models.into_iter().map(model).collect()
}

fn agents(work: &Work<'_>, rows: &Rows) -> Vec<super::Named> {
    let mut agents: BTreeMap<String, u64> = BTreeMap::new();
    for (at, agent, _, n) in rows.messages() {
        if at >= work.from {
            *agents.entry(agent_name(work, agent)).or_default() += n;
        }
    }
    let every = agents.len();
    super::top(agents, every)
}

fn minutes(work: &Work<'_>) -> Vec<Minute> {
    let from = work.now - TimeDelta::minutes(MINUTES);
    let ago = |at: DateTime<Utc>| (work.now - at).num_minutes();
    let mut counts: BTreeMap<i64, u64> = BTreeMap::new();
    for worked in work.since(from) {
        *counts.entry(ago(worked.at())).or_default() += 1;
    }
    for (at, n) in work
        .sessions
        .iter()
        .flat_map(|seen| seen.facts.messages.range(from..))
    {
        *counts.entry(ago(*at)).or_default() += n;
    }
    let minute = |back: i64| Minute {
        name: work
            .zone
            .wall(work.now - TimeDelta::minutes(back))
            .format("%H:%M")
            .to_string(),
        n: Num(counts.get(&back).copied().unwrap_or(0)),
    };
    (0..MINUTES).rev().map(minute).collect()
}
