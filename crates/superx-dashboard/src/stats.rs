//! What the sections of the page Status under its front count, for one range
//! of time. Each file of this folder is a section or what several share; all
//! of them count the same calls and replies, walked once in [`steps`]. The
//! definitions were written on 2026-12-28 from
//! `crates/superx-mod-ui/src/stats.rs` at 4dbd49c9 and from the page the
//! operator approved that day.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::bands::Bands;
use crate::range::Range;
use crate::rows::Rows;
use crate::say::Amount;
use crate::sums::Both;
use crate::today::boxes::boxes;
use crate::today::Page;
use crate::work::{Seen, Work};

pub mod clock;
pub mod code;
pub mod comparison;
pub mod credit;
pub mod deviations;
pub mod exposure;
pub mod fleet;
pub mod group;
pub mod history;
pub mod lamps;
pub mod landed;
pub mod quality;
pub mod slots;
pub mod steps;
pub mod systems;
pub mod texts;
pub mod tokens;
pub mod totals;
pub mod worth;

use steps::Span;

/// A count of things.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/", type = "number")]
pub struct Num(pub u64);

/// Every section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Stats {
    /// All that is held, in words, for what counts all of it: `all 30 days`.
    pub held: String,
    /// Where the measures turn from right to wrong.
    pub bands: Bands,
    /// The lamps of the section Warnings.
    pub lamps: Vec<lamps::Lamp>,
    /// The six numbers under them.
    pub numbers: Vec<lamps::Number>,
    /// The section Worth, of four weeks.
    pub worth: worth::Weeks,
    /// The size of each model's token.
    pub tokens: Vec<tokens::Token>,
    /// What the whole range comes to.
    pub totals: totals::Totals,
    /// The range hour by hour, or day by day.
    pub slots: Vec<slots::Slot>,
    /// The range as a clock, in the section Models.
    pub clock: clock::DayClock,
    /// The section Code.
    pub code: code::Code,
    /// The section Quality.
    pub quality: quality::Checks,
    /// The section Deviations.
    pub deviations: deviations::Deviations,
    /// The section Fleet, and the tables of Productivity.
    pub fleet: fleet::Fleet,
    /// What left this machine.
    pub exposure: exposure::Exposure,
    /// The section Model comparison, of all that is held.
    pub comparison: comparison::Comparison,
    /// The section History.
    pub history: history::History,
    /// The section Systems.
    pub systems: systems::Systems,
}

/// Every section of `range`.
#[must_use]
pub fn stats(page: &Page<'_, '_>, rows: &Rows, range: Range) -> Stats {
    let work = page.work;
    let span = Span::of(work, range.from(work));
    let landed = landed::landed(&span, page.grounds);
    let deviations = deviations::deviations(&span);
    let exposure = exposure::exposure(&span);
    let totals = totals::totals(&span, &landed);
    let slots = slots::slots(&span);
    let systems = systems::systems(page, rows);
    let lit = boxes(page);
    let of = lamps::Sections {
        totals: &totals,
        deviations: &deviations,
        exposure: &exposure,
        systems: &systems,
    };
    Stats {
        held: crate::range::all(work),
        bands: work.params.bands,
        lamps: lamps::lamps(page, &lit, of),
        numbers: lamps::numbers(page, &lit, &totals),
        worth: worth::weeks(work, page.grounds),
        tokens: tokens::tokens(work),
        clock: clock::clock(page, &span, range),
        code: code::code(&span, landed),
        quality: quality::quality(&span),
        fleet: fleet::fleet(&span),
        comparison: comparison::comparison(work, page.grounds),
        history: history::history(work, rows),
        systems,
        totals,
        slots,
        deviations,
        exposure,
    }
}

/// A name and how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Named {
    /// As it is shown.
    pub name: String,
    /// With nothing left out, for the pointer.
    pub whole: String,
    /// How many.
    pub n: Num,
}

/// The `most` names with the highest counts, the highest first.
fn top<K: Ord + ToString>(counts: BTreeMap<K, u64>, most: usize) -> Vec<Named> {
    let mut all: Vec<(K, u64)> = counts.into_iter().collect();
    all.sort_by(|(a, more), (b, less)| less.cmp(more).then_with(|| a.cmp(b)));
    let named = all.into_iter().take(most).map(|(name, n)| Named {
        name: name.to_string(),
        whole: name.to_string(),
        n: Num(n),
    });
    named.collect()
}

/// A session as a row names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Who {
    /// Its product and task.
    pub name: String,
    /// The beginning of its key.
    pub short: String,
    /// The address of its conversation.
    pub opens: String,
}

/// How `seen` is named.
fn who(work: &Work<'_>, seen: &Seen<'_>) -> Who {
    let place = work.last_own(seen).map(|last| &last.place);
    let product = |place| crate::labels::product(place);
    let name = place.map_or_else(
        || crate::labels::NO_PRODUCT.to_string(),
        |place| {
            let task = place.task.as_ref().filter(|_| place.product.is_some());
            task.map_or_else(
                || product(place),
                |task| format!("{} {task}", product(place)),
            )
        },
    );
    Who {
        name,
        short: crate::front::now::short(&seen.name.key),
        opens: crate::talk::address(seen.name),
    }
}

/// `both` for each of `n` things; none of nothing.
fn each(work: &Work<'_>, both: Both, n: u64) -> Option<Amount> {
    let of = |tokens: f64| crate::sums::share(tokens, n as f64);
    let counted = of(both.n as f64)?;
    let exact = |amount: Amount, exact: f64| Amount { n: exact, ..amount };
    let one = both.one.and_then(of);
    let rounded = Both {
        n: crate::say::whole(counted),
        one,
        without: both.without,
    };
    let mut amount = exact(work.amount(rounded), counted);
    if let (Some(twin), Some(one)) = (amount.one.take(), one) {
        amount.one = Some(Box::new(exact(*twin, one)));
    }
    Some(amount)
}

#[cfg(test)]
#[path = "tests/stats.rs"]
mod tests;
