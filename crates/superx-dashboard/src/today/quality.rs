//! How each model behaves, over thirty days. The models got different work, so
//! it does not say which is better.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::board::month;
use crate::labels::{self, Label};
use crate::say::{self, percent, Amount};
use crate::sums::Sum;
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
    /// Of tokens: as it is shown in one size.
    pub one: Option<String>,
}

/// What is counted for one model.
#[derive(Default)]
struct Counted<'w, 'a> {
    replies: Vec<&'w Worked<'a>>,
    turns: u64,
    stops: u64,
}

/// What is measured of one model with one effort that answered a turn.
pub(super) struct Measured<'w> {
    /// The model and the effort.
    pub mind: &'w Mind,
    /// What they are called.
    pub label: Label,
    /// The operator's turns it answered first.
    pub turns: u64,
    /// Whether those are too few to judge by.
    pub is_too_few: bool,
    /// The share of its commands that failed; none without a command.
    pub failed: Option<f64>,
    /// How often the operator stopped it, for 100 turns.
    pub stops: f64,
    /// Minutes of work for a turn.
    pub work: f64,
    /// The middle time of one reply, in seconds; none when none is known.
    pub took: Option<f64>,
    /// The share of its written tokens spent thinking; none when not captured.
    pub thinking: Option<f64>,
    /// Tokens written for a turn.
    pub written: Amount,
}

const COLUMNS: [&str; 6] = [
    "Commands that failed",
    "You stopped it, for 100 turns",
    "Minutes of work for a turn",
    "Time for one reply",
    "Share spent thinking",
    "Tokens written for a turn",
];

/// Every model and effort that answered a turn in thirty days, the most turns
/// first. A turn belongs to the model that answered it first.
pub(super) fn measured<'w>(page: &Page<'w, '_>) -> Vec<Measured<'w>> {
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
    let all = minds.iter();
    all.map(|(mind, counted)| measure(page, mind, counted))
        .collect()
}

fn measure<'w>(page: &Page<'w, '_>, mind: &'w Mind, counted: &Counted<'_, '_>) -> Measured<'w> {
    let sum = Sum::of(counted.replies.iter().copied());
    let calls = counted.replies.iter().flat_map(|worked| &worked.calls);
    let results = Results::of(calls.filter_map(|called| called.done), page.work.params);
    let turns = counted.turns as f64;
    let took = counted.replies.iter().filter(|worked| !worked.slept);
    let took = took.map(|worked| worked.model_time.as_seconds_f64());
    // To the nearest token.
    let each = (sum.written + counted.turns / 2) / counted.turns.max(1);
    Measured {
        mind,
        label: labels::mind(page.work, mind),
        turns: counted.turns,
        is_too_few: counted.turns < page.work.params.limits.few_turns,
        failed: results.failed_share(),
        stops: counted.stops as f64 * 100.0 / turns,
        work: sum.working_time().as_seconds_f64() / 60.0 / turns,
        took: middle(took.collect()),
        thinking: sum.thinking_share(),
        written: page.work.amount(sum.both(each, sum.one.written / turns)),
    }
}

pub(super) fn quality(measured: &[Measured<'_>]) -> Quality {
    Quality {
        columns: COLUMNS.map(str::to_string).to_vec(),
        rows: measured.iter().map(judged).collect(),
    }
}

/// The seven numbers of one model, in one line, and that they are of other
/// work than another model's.
pub(super) fn hover(of: &Measured<'_>) -> String {
    let judged = judged(of);
    let few = if of.is_too_few {
        ", too few to judge"
    } else {
        ""
    };
    let mut said = format!(
        "{}: {} from you{few}",
        judged.name,
        say::many(of.turns, "turn", "turns")
    );
    for (name, cell) in COLUMNS.iter().zip(&judged.cells) {
        said.push_str(&format!(" · {}: {}", name.to_lowercase(), cell.said));
    }
    format!(
        "{said}{}. The models got different work.",
        of.written.beside()
    )
}

/// A measure, and what is said when there is none.
fn cell(n: Option<f64>, none: &str, say: impl Fn(f64) -> String) -> Cell {
    Cell {
        said: n.map_or_else(|| none.to_string(), say),
        n,
        one: None,
    }
}

fn judged(of: &Measured<'_>) -> Judged {
    Judged {
        name: of.label.whole(),
        colour: of.label.colour.clone(),
        turns: say::count(of.turns),
        is_too_few: of.is_too_few,
        cells: vec![
            cell(of.failed, "no command", percent),
            cell(Some(of.stops), "no turn", |n| format!("{n:.0}")),
            cell(Some(of.work), "no turn", |n| format!("{n:.1}")),
            cell(of.took, "not known", |secs| format!("{secs:.0} s")),
            cell(of.thinking, "not captured", percent),
            Cell {
                n: Some(of.written.n),
                said: of.written.short.clone(),
                one: of.written.one.as_ref().map(|one| one.short.clone()),
            },
        ],
    }
}
