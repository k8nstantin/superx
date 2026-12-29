//! The answer of the page Status: its head, the foot of its menu, and the table
//! of the sessions that run. The page draws it; every number of it is of one
//! moment and one range.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::adapters::Stands;
use crate::days::Days;
use crate::facts::Facts;
use crate::ground::grounds;
use crate::held::Going;
use crate::outside::Outside;
use crate::params::Params;
use crate::range::Range;
use crate::say::{count, when};
use crate::states::State;
use crate::stats::{stats, Stats};
use crate::tasks::tasks;
use crate::time::Zone;
use crate::today::boxes::stands;
use crate::today::{one_size, OneSize, Page, Tone};
use crate::work::{Seen, Work};

pub mod changed;
pub mod doing;
pub mod now;

/// Everything the page Status shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Status {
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
    /// The sessions that run or are paused.
    pub now: now::Now,
    /// Every other section, of the range.
    pub stats: Stats,
}

/// A light at the foot of the menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Light {
    /// Its colour.
    pub tone: Tone,
    /// What stands beside it.
    pub said: String,
    /// What the pointer says of it.
    pub hover: String,
}

/// The page at `now`, of one range.
#[must_use]
pub fn status(
    (now, zone): (DateTime<Utc>, Zone),
    (facts, going): (&Facts, &Going),
    outside: &Outside,
    params: &Params,
    range: Range,
) -> Status {
    let work = Work::at((now, zone), facts, outside, params);
    let grounds = grounds(&work);
    let tasks = tasks(&work, &grounds);
    let days = Days::of(&work, &grounds);
    let page = Page {
        work: &work,
        grounds: &grounds,
        tasks: &tasks,
        going,
        days: &days,
    };
    Status {
        as_of: zone.wall(now).format("%H:%M").to_string(),
        page_secs: u32::try_from(params.page.as_secs()).unwrap_or(u32::MAX),
        one_size: one_size(&work),
        ranges: Range::EVERY.to_vec(),
        range,
        said: range.said(&work),
        capture: capture(&work, going),
        adapters: adapters(&work),
        running: running(&work),
        now: now::now(&work, &tasks, range.from(&work)),
        stats: stats(&page, &facts.rows, range),
    }
}

/// How many sessions run, for the menu.
pub(crate) fn running(work: &Work<'_>) -> usize {
    let runs = |seen: &&Seen<'_>| seen.state == State::Running;
    work.sessions.iter().filter(runs).count()
}

/// Whether everything is captured, by the database and by what each adapter
/// says of itself.
pub(crate) fn capture(work: &Work<'_>, going: &Going) -> Light {
    let light = |tone, said: &str, hover: String| Light {
        tone,
        said: said.to_string(),
        hover,
    };
    if let Some((since, _)) = &going.failing {
        let since = when(*since, work.now, work.zone);
        let hover = format!("The database gives no answer since {since}: these numbers are old");
        return light(Tone::Bad, "Capture not known", hover);
    }
    let mut worst = light(Tone::Good, "Capture up to date", String::new());
    let mut lines = Vec::new();
    for (adapter, stands) in stands(work) {
        let (tone, said, line) = match stands {
            Some(Stands::UpToDate) => (Tone::Good, "Capture up to date", "up to date".to_string()),
            Some(Stands::Behind { bytes, since, .. }) => {
                let since = when(*since, work.now, work.zone);
                let line = format!("{} bytes wait, since {since}", count(*bytes));
                (Tone::Bad, "Capture behind", line)
            }
            Some(Stands::Stopped) => (Tone::Bad, "Capture stopped", "does not run".to_string()),
            None => (
                Tone::NotKnown,
                "Capture not known",
                "gives no answer".to_string(),
            ),
        };
        lines.push(format!("{adapter}: {line}"));
        // What is broken is said before what is not known.
        let is_worse = match tone {
            Tone::Bad => worst.tone != Tone::Bad,
            Tone::NotKnown => worst.tone == Tone::Good,
            Tone::Good | Tone::Look => false,
        };
        if is_worse {
            worst = light(tone, said, String::new());
        }
    }
    worst.hover = lines.join("\n");
    worst
}

/// How many adapters run.
pub(crate) fn adapters(work: &Work<'_>) -> Light {
    let stands = stands(work);
    let is_up =
        |stands: &Option<&Stands>| matches!(stands, Some(Stands::UpToDate | Stands::Behind { .. }));
    let up = stands.iter().filter(|(_, stands)| is_up(stands)).count();
    let lines = stands.iter().map(|(name, stands)| match stands {
        Some(Stands::UpToDate | Stands::Behind { .. }) => format!("{name}: runs"),
        Some(Stands::Stopped) => format!("{name}: does not run"),
        None => format!("{name}: gives no answer"),
    });
    let is_stopped = stands
        .iter()
        .any(|(_, stands)| *stands == Some(&Stands::Stopped));
    Light {
        tone: match (up == stands.len(), is_stopped) {
            (true, _) => Tone::Good,
            (false, true) => Tone::Bad,
            (false, false) => Tone::NotKnown,
        },
        said: format!("{up} of {} adapters", stands.len()),
        hover: lines.collect::<Vec<_>>().join("\n"),
    }
}

#[cfg(test)]
#[path = "tests/front.rs"]
mod tests;
