//! The section Quality: whether the calls worked, at which hour they did not,
//! how soon work was checked, and what was waited for.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::{SessionName, Text};
use crate::marks::Mark;
use crate::say::{time, Amount};
use crate::sums::share;
use crate::time::middle;
use crate::work::Seen;

use super::group::Tally;
use super::steps::Span;
use super::{who, Num, Who};

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Checks {
    /// The tools, the most used first.
    pub tools: Vec<Tool>,
    /// The hours of the day with a call.
    pub hours: Vec<Hour>,
    /// From the first change of a session that is not checked to the next test
    /// or build, the middle one, in seconds.
    pub checked_secs: Option<f64>,
    /// How long a text stood that was written again, the middle one.
    pub lived_secs: Option<f64>,
    /// The sessions whose context was emptied.
    pub emptied: Vec<Emptied>,
    /// What the agents' programs waited for.
    pub waits: Vec<Wait>,
}

/// What became of the calls of one tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Tool {
    /// Its name.
    pub name: String,
    /// Answered.
    pub answered: Num,
    /// Failed.
    pub failed: Num,
    /// Refused.
    pub refused: Num,
    /// Without an answer yet.
    pub open: Num,
}

/// The calls of one hour of the day.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Hour {
    /// `14:00`.
    pub name: String,
    /// Its calls.
    pub calls: Num,
    /// Those that failed, of 1.
    pub failed: Option<f64>,
}

/// A session whose context was emptied.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Emptied {
    /// The session.
    pub who: Who,
    /// How often.
    pub times: Num,
    /// The largest context it had when it was; none when that is not said.
    pub largest: Option<Amount>,
}

/// One thing that was waited for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Wait {
    /// What.
    pub name: String,
    /// How often.
    pub times: Num,
    /// How long in all.
    pub all: String,
    /// The longest.
    pub longest: String,
}

/// What the agents' programs call a wait, and what it is.
const WAITS: [(&str, &str); 3] = [
    ("turn_duration", "Turns, from your line to the answer"),
    ("compact_boundary", "Emptying a context"),
    ("stop_hook_summary", "Hooks at the end of a turn"),
];

/// The section of `span`.
#[must_use]
pub fn quality(span: &Span<'_, '_>) -> Checks {
    let lived = span.steps.iter().filter_map(|step| step.known.lived);
    Checks {
        tools: tools(span),
        hours: hours(span),
        checked_secs: middle(until_checked(span)),
        lived_secs: middle(lived.map(|lived| lived.as_seconds_f64()).collect()),
        emptied: emptied(span),
        waits: waits(span),
    }
}

fn tools(span: &Span<'_, '_>) -> Vec<Tool> {
    let mut tools: BTreeMap<&Text, Tally<'_>> = BTreeMap::new();
    for step in &span.steps {
        tools.entry(&step.called.asked.tool).or_default().step(step);
    }
    let all = |tally: &Tally<'_>| tally.ended() + tally.refused + tally.open;
    let mut tools: Vec<_> = tools.into_iter().collect();
    tools.sort_by_key(|(_, tally)| std::cmp::Reverse(all(tally)));
    let most = span.work.params.lists.short;
    let tool = |(name, tally): (&Text, Tally<'_>)| Tool {
        name: name.to_string(),
        answered: Num(tally.answered),
        failed: Num(tally.failed),
        refused: Num(tally.refused),
        open: Num(tally.open),
    };
    tools.into_iter().take(most).map(tool).collect()
}

fn hours(span: &Span<'_, '_>) -> Vec<Hour> {
    let mut hours: BTreeMap<u32, Tally<'_>> = BTreeMap::new();
    for step in &span.steps {
        let hour = span.work.zone.hour(step.at());
        hours.entry(hour).or_default().step(step);
    }
    let hour = |(hour, tally): (u32, Tally<'_>)| {
        let calls = tally.ended() + tally.refused + tally.open;
        Hour {
            name: format!("{hour:02}:00"),
            calls: Num(calls),
            failed: share(tally.failed as f64, calls as f64),
        }
    };
    hours.into_iter().map(hour).collect()
}

/// For each session, from each first change to the next test or build.
fn until_checked(span: &Span<'_, '_>) -> Vec<f64> {
    let mut since: HashMap<&SessionName, DateTime<Utc>> = HashMap::new();
    let mut gaps = Vec::new();
    for step in &span.steps {
        if step.verifies() {
            let changed = since.remove(step.seen.name);
            gaps.extend(changed.map(|changed| (step.at() - changed).as_seconds_f64()));
        }
        if step.change.is_some() {
            since.entry(step.seen.name).or_insert_with(|| step.at());
        }
    }
    gaps
}

fn emptied(span: &Span<'_, '_>) -> Vec<Emptied> {
    let of = |seen: &Seen<'_>| {
        let marks = &seen.facts.marks;
        let mut times = 0;
        let mut largest = None;
        for (_, mark, n) in marks.since(span.from) {
            if let Mark::Emptied(held) = mark {
                times += n;
                largest = largest.max(*held);
            }
        }
        (times > 0).then(|| Emptied {
            who: who(span.work, seen),
            times: Num(times),
            largest: largest.map(Amount::tokens),
        })
    };
    let mut emptied: Vec<Emptied> = span.work.sessions.iter().filter_map(of).collect();
    emptied.sort_by_key(|emptied| std::cmp::Reverse(emptied.times));
    emptied.truncate(span.work.params.lists.short);
    emptied
}

fn waits(span: &Span<'_, '_>) -> Vec<Wait> {
    let mut waits: BTreeMap<&Text, (u64, u64, u64)> = BTreeMap::new();
    let marks = span.work.sessions.iter();
    for (_, mark, n) in marks.flat_map(|seen| seen.facts.marks.since(span.from)) {
        if let Mark::Waited { what, millis } = mark {
            let (times, all, longest) = waits.entry(what).or_default();
            *times += n;
            *all = all.saturating_add(millis.saturating_mul(n));
            *longest = (*longest).max(*millis);
        }
    }
    let mut waits: Vec<_> = waits.into_iter().collect();
    waits.sort_by_key(|(_, (_, all, _))| std::cmp::Reverse(*all));
    let said = |millis: u64| {
        let millis = i64::try_from(millis).unwrap_or(i64::MAX);
        time(TimeDelta::try_milliseconds(millis).unwrap_or(TimeDelta::MAX))
    };
    let wait = |(what, (times, all, longest)): (&Text, (u64, u64, u64))| {
        let known = WAITS.iter().find(|(own, _)| **own == **what);
        Wait {
            name: known.map_or_else(|| what.replace('_', " "), |(_, name)| (*name).to_string()),
            times: Num(times),
            all: said(all),
            longest: said(longest),
        }
    };
    waits.into_iter().map(wait).collect()
}
