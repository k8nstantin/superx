//! The answer of the page Sessions: every session of a range, in the rows of
//! the table Running now: those that run, those that are paused, and those
//! that ended.

use std::cmp::Reverse;

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::Facts;
use crate::front::now::{self, NowRow};
use crate::front::{adapters, capture, running, Light};
use crate::ground::grounds;
use crate::held::Going;
use crate::outside::Outside;
use crate::params::Params;
use crate::range::Range;
use crate::states::State;
use crate::tasks::tasks;
use crate::time::Zone;
use crate::today::{one_size, OneSize};
use crate::work::{Seen, Work};

/// The ranges the page can be asked for, in their order.
pub const RANGES: [Range; 4] = [Range::Day, Range::Week, Range::Month, Range::All];
/// The one it opens with, as its approved design has it.
pub const OPENS_WITH: Range = Range::Week;

/// Everything the page Sessions shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Sessions {
    /// The time on the wall the numbers are of.
    pub as_of: String,
    /// How often the page asks again, in seconds.
    pub page_secs: u32,
    /// Whose token the one size is.
    pub one_size: OneSize,
    /// The ranges it can be asked for, in their order.
    pub ranges: Vec<Range>,
    /// The one it is of.
    pub range: Range,
    /// That one in words.
    pub said: String,
    /// Whether everything is captured.
    pub capture: Light,
    /// How many adapters run.
    pub adapters: Light,
    /// How many sessions run.
    pub running: usize,
    /// Those that run, those that are paused, then those that ended; in each
    /// the one with the newest line first.
    pub rows: Vec<NowRow>,
}

/// The page at `now`, of one range. A session that has not ended is in it at
/// every range; one that ended, when its last line is of the range.
#[must_use]
pub fn sessions(
    (now, zone): (DateTime<Utc>, Zone),
    (facts, going): (&Facts, &Going),
    outside: &Outside,
    params: &Params,
    range: Range,
) -> Sessions {
    let work = Work::at((now, zone), facts, outside, params);
    let grounds = grounds(&work);
    let tasks = tasks(&work, &grounds);
    let from = range.from(&work);
    let is_of = |seen: &&Seen<'_>| seen.state != State::Ended || seen.last.at >= from;
    let mut all: Vec<&Seen<'_>> = work.sessions.iter().filter(is_of).collect();
    all.sort_by_key(|seen| (seen.state, Reverse(seen.last.at), seen.name));
    let rows = all.into_iter().map(|seen| {
        let (_, row) = now::row(&work, &tasks, seen, from);
        row
    });
    Sessions {
        as_of: zone.wall(now).format("%H:%M").to_string(),
        page_secs: u32::try_from(params.page.as_secs()).unwrap_or(u32::MAX),
        one_size: one_size(&work),
        ranges: RANGES.to_vec(),
        range,
        said: range.said(&work),
        capture: capture(&work, going),
        adapters: adapters(&work),
        running: running(&work),
        rows: rows.collect(),
    }
}

#[cfg(test)]
#[path = "tests/sessions.rs"]
mod tests;
