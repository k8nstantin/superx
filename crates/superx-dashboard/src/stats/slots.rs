//! The range hour by hour, or day by day when it is long.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Datelike as _, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::SessionName;
use crate::labels;
use crate::rows::start;
use crate::say::Amount;
use crate::sums::Both;
use crate::time::Zone;

use super::group::Tally;
use super::steps::Span;
use super::Num;

/// One hour or one day.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Slot {
    /// `14:00`, `27 Dec`.
    pub name: String,
    /// Lines put in.
    pub added: Num,
    /// Lines taken out.
    pub removed: Num,
    /// Tests passed.
    pub passed: Num,
    /// Tests failed.
    pub failed: Num,
    /// Calls that failed.
    pub fails: Num,
    /// Sessions that wrote.
    pub sessions: Num,
    /// Tokens sent new or stored.
    pub fresh: Amount,
    /// Tokens read from the store.
    pub cached: Amount,
    /// Tokens of thinking.
    pub thinking: Amount,
    /// Tokens written of each product.
    pub products: BTreeMap<String, Amount>,
}

/// What is counted for one of them.
#[derive(Default)]
struct Counted<'a> {
    tally: Tally<'a>,
    cached: Both,
    products: BTreeMap<String, Both>,
    sessions: BTreeSet<&'a SessionName>,
}

/// How the range is parted.
#[derive(Clone, Copy)]
struct Parts {
    zone: Zone,
    by_day: bool,
}

impl Parts {
    /// The number of the part `at` is in.
    fn of(self, at: DateTime<Utc>) -> i64 {
        if self.by_day {
            i64::from(self.zone.day(at).num_days_from_ce())
        } else {
            crate::rows::hour(at)
        }
    }

    fn name(self, part: i64) -> String {
        if self.by_day {
            let day = i32::try_from(part)
                .ok()
                .and_then(chrono::NaiveDate::from_num_days_from_ce_opt);
            day.map_or_else(String::new, |day| day.format("%-d %b").to_string())
        } else {
            self.zone.wall(start(part)).format("%H:00").to_string()
        }
    }
}

/// Every hour or day of the range, the empty ones among them.
#[must_use]
pub fn slots(span: &Span<'_, '_>) -> Vec<Slot> {
    let work = span.work;
    let hours = i64::from(work.params.spans.by_day_after_hours);
    let parts = Parts {
        zone: work.zone,
        by_day: work.now - span.from > TimeDelta::hours(hours),
    };
    let mut counted: BTreeMap<i64, Counted<'_>> = (parts.of(span.from)..=parts.of(work.now))
        .map(|part| (part, Counted::default()))
        .collect();
    for (_, worked) in &span.replies {
        let one = counted.entry(parts.of(worked.at())).or_default();
        let tokens = &worked.reply.piece.tokens;
        one.tally.reply(worked);
        one.cached.add(tokens.cached, worked.scale);
        let product = one.products.entry(labels::product(&worked.place));
        product.or_default().add(tokens.written, worked.scale);
        one.sessions.insert(worked.session);
    }
    for step in &span.steps {
        let one = counted.entry(parts.of(step.at())).or_default();
        one.tally.step(step);
    }
    let slot = |(part, one): (i64, Counted<'_>)| {
        let products = one.products.into_iter();
        Slot {
            name: parts.name(part),
            added: Num(one.tally.added),
            removed: Num(one.tally.removed),
            passed: Num(one.tally.tests.passed),
            failed: Num(one.tally.tests.failed),
            fails: Num(one.tally.failed),
            sessions: Num(crate::len64(one.sessions.len())),
            fresh: work.amount(one.tally.fresh),
            cached: work.amount(one.cached),
            thinking: work.amount(one.tally.sum.thinking_both()),
            products: products
                .map(|(name, both)| (name, work.amount(both)))
                .collect(),
        }
    };
    counted.into_iter().map(slot).collect()
}
