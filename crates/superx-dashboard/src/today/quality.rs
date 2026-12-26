//! How each model behaves, over thirty days. The models got different work, so
//! it does not say which is better.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::board::month;
use crate::labels;
use crate::say::{self, percent, tokens};
use crate::sums::{share, Sum};
use crate::time::middle;
use crate::today::{boxes::Results, Page};
use crate::work::{Mind, Worked};

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Quality {
    /// The names of the measures, in the order of a row's cells.
    pub columns: Vec<String>,
    /// Each model and effort.
    pub rows: Vec<Judged>,
}

/// One model with one effort.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Judged {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// The operator's turns it answered.
    pub turns: String,
    /// Whether those are too few to judge by.
    pub is_too_few: bool,
    /// Its measures.
    pub cells: Vec<Cell>,
}

/// One measure of one model.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Cell {
    /// The number; none when there is none.
    pub n: Option<f64>,
    /// As it is shown.
    pub said: String,
}

/// What is counted for one model.
#[derive(Default)]
struct Counted<'w, 'a> {
    replies: Vec<&'w Worked<'a>>,
    turns: u64,
    stops: u64,
}

const COLUMNS: [&str; 6] = [
    "Commands that failed",
    "You stopped it, for 100 turns",
    "Minutes of work for a turn",
    "Time for one reply",
    "Share spent thinking",
    "Tokens written for a turn",
];

pub(super) fn quality(page: &Page<'_, '_>) -> Quality {
    let work = page.work;
    let from = month(work.zone, work.now);
    let mut minds: BTreeMap<&Mind, Counted<'_, '_>> = BTreeMap::new();
    for worked in work.since(from) {
        minds.entry(&worked.mind).or_default().replies.push(worked);
    }
    for turn in work.turns.iter().filter(|turn| turn.at >= from) {
        if let Some(counted) = turn.mind.as_ref().and_then(|mind| minds.get_mut(mind)) {
            counted.turns += 1;
        }
    }
    for seen in &work.sessions {
        let own = work.replies_of(seen);
        for stop in seen.facts.stops.iter().filter(|stop| **stop >= from) {
            let after = own.partition_point(|worked| worked.at() <= *stop);
            let stopped = after.checked_sub(1).and_then(|place| own.get(place));
            if let Some(counted) = stopped.and_then(|worked| minds.get_mut(&worked.mind)) {
                counted.stops += 1;
            }
        }
    }
    let mut minds: Vec<_> = minds
        .into_iter()
        .filter(|(_, counted)| counted.turns > 0)
        .collect();
    minds.sort_by_key(|(_, counted)| std::cmp::Reverse(counted.turns));
    Quality {
        columns: COLUMNS.map(str::to_string).to_vec(),
        rows: minds
            .iter()
            .map(|(mind, counted)| judged(page, mind, counted))
            .collect(),
    }
}

/// A measure, and what is said when there is none.
fn cell(n: Option<f64>, none: &str, say: impl Fn(f64) -> String) -> Cell {
    Cell {
        said: n.map_or_else(|| none.to_string(), say),
        n,
    }
}

fn judged(page: &Page<'_, '_>, mind: &Mind, counted: &Counted<'_, '_>) -> Judged {
    let label = labels::mind(page.work, mind);
    let sum = Sum::of(counted.replies.iter().copied());
    let calls = counted.replies.iter().flat_map(|worked| &worked.calls);
    let results = Results::of(calls.filter_map(|called| called.done), page.work.params);
    let turns = counted.turns as f64;
    let took = counted.replies.iter().filter(|worked| !worked.slept);
    let took = middle(
        took.map(|worked| worked.model_time.as_seconds_f64())
            .collect(),
    );
    let work = sum.working_time().as_seconds_f64() / 60.0;
    Judged {
        name: label.whole(),
        colour: label.colour,
        turns: say::count(counted.turns),
        is_too_few: counted.turns < page.work.params.limits.few_turns,
        cells: vec![
            cell(results.failed_share(), "no command", percent),
            cell(share(counted.stops as f64 * 100.0, turns), "no turn", |n| {
                format!("{n:.0}")
            }),
            cell(share(work, turns), "no turn", |n| format!("{n:.1}")),
            cell(took, "not known", |secs| format!("{secs:.0} s")),
            cell(sum.thinking_share(), "not captured", percent),
            cell(share(sum.written as f64, turns), "no turn", |n| {
                tokens(format!("{n:.0}").parse().unwrap_or(sum.written))
            }),
        ],
    }
}
