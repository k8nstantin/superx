//! The section Worth: in each of the last four weeks, the lines that landed
//! and stayed for a million tokens written.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::days::Day;
use crate::ground::Ground;
use crate::labels;
use crate::landings::Landing;
use crate::say::Amount;
use crate::sums::Both;
use crate::work::Work;

/// How many weeks the page draws.
const WEEKS: i32 = 4;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Weeks {
    /// The weeks, this one last.
    pub each: Vec<Week>,
    /// Of all of them together.
    pub all: Rate,
}

/// Lines that stayed for a million tokens written.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Rate {
    /// By the tokens as counted; none when too few were written to say.
    pub n: Option<f64>,
    /// By the tokens in one size; none while one of them has no size.
    pub one: Option<f64>,
}

/// One week.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Week {
    /// `22 – 28 Dec`, `this week`.
    pub name: String,
    /// The lines that landed and stayed; under zero when more was taken out.
    #[ts(type = "number")]
    pub kept: i64,
    /// The tokens written.
    pub written: Amount,
    /// The measure.
    pub rate: Rate,
    /// What each model wrote, the most first.
    pub models: Vec<Writer>,
    /// Landings that brought more lines than the parameter says.
    pub apart: Vec<Apart>,
}

/// What one model wrote.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Writer {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// Its tokens.
    pub written: Amount,
}

/// A landing drawn apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Apart {
    /// Its day.
    pub when: String,
    /// Its lines that stayed.
    #[ts(type = "number")]
    pub lines: i64,
}

/// The measure of a span: a day's own, of a day that holds only these two.
fn rate(work: &Work<'_>, kept: i64, written: Both) -> Rate {
    let day = Day {
        stayed: Some(kept),
        written,
        ..Day::default()
    };
    let said = day.lines_for_a_million(work.params.limits.value_tokens);
    Rate {
        n: said.map(|(n, _)| n),
        one: said.and_then(|(_, one)| one),
    }
}

/// The four weeks that end with this moment.
#[must_use]
pub fn weeks(work: &Work<'_>, grounds: &[Ground<'_>]) -> Weeks {
    let mut all = (0, Both::default());
    let each = (0..WEEKS).rev().map(|back| {
        let to = work.now - TimeDelta::weeks(back.into());
        let from = to - TimeDelta::weeks(1);
        let name = if back == 0 {
            "this week".to_string()
        } else {
            let day = |at| work.zone.wall(at).format("%-d %b").to_string();
            format!("{} – {}", day(from), day(to))
        };
        week(work, grounds, (name, from, to), &mut all)
    });
    Weeks {
        each: each.collect(),
        all: rate(work, all.0, all.1),
    }
}

fn week(
    work: &Work<'_>,
    grounds: &[Ground<'_>],
    (name, from, to): (String, DateTime<Utc>, DateTime<Utc>),
    (all_kept, all_written): &mut (i64, Both),
) -> Week {
    let most = work.params.limits.apart_lines;
    let landings = grounds.iter().flat_map(Ground::own_landings);
    let landings = landings.filter(|landing| from < landing.at && landing.at <= to);
    let is_apart = |landing: &&Landing| landing.added.saturating_add(landing.removed) > most;
    let (apart, usual): (Vec<_>, Vec<_>) = landings.partition(is_apart);
    let kept = usual.iter().map(|landing| landing.stayed()).sum();
    let mut all = Both::default();
    let mut models: BTreeMap<(String, String), Both> = BTreeMap::new();
    for worked in work.since(from).filter(|worked| worked.at() <= to) {
        let label = labels::mind(work, &worked.mind);
        let written = worked.reply.piece.tokens.written;
        all.add(written, worked.scale);
        all_written.add(written, worked.scale);
        let model = models.entry((label.model, label.colour)).or_default();
        model.add(written, worked.scale);
    }
    *all_kept += kept;
    let mut models: Vec<_> = models.into_iter().collect();
    models.sort_by_key(|(_, both)| std::cmp::Reverse(both.n));
    Week {
        name,
        kept,
        rate: rate(work, kept, all),
        written: work.amount(all),
        models: models
            .into_iter()
            .map(|((name, colour), both)| Writer {
                name,
                colour,
                written: work.amount(both),
            })
            .collect(),
        apart: apart
            .into_iter()
            .map(|landing| Apart {
                when: work.zone.wall(landing.at).format("%-d %b").to_string(),
                lines: landing.stayed(),
            })
            .collect(),
    }
}
