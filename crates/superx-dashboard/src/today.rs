//! The answer of the page Today: what runs, what needs a look, where the
//! tokens went, what the operator and the agents did, and what could be better.
//! Every number of it is of one moment.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::{Facts, Text};
use crate::ground::{self, grounds, Ground};
use crate::held::Going;
use crate::labels;
use crate::outside::Outside;
use crate::params::Params;
use crate::say;
use crate::tasks::{tasks, Task};
use crate::time::Zone;
use crate::work::{Work, Worked};

pub mod advice;
pub mod boxes;
pub mod consumption;
pub mod contexts;
pub mod flow;
pub mod operator;
pub mod quality;
pub mod running;
pub mod table;

/// Whether something is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// It is right.
    Good,
    /// It needs a look.
    Look,
    /// It is broken.
    Bad,
    /// It is not known.
    NotKnown,
}

/// A part of a bar, or one of its bars: its length, its colour, and what the
/// pointer says of it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Part {
    /// How long it is.
    pub n: f64,
    /// Its colour.
    pub colour: String,
    /// Its name and number.
    pub hover: String,
}

/// A colour and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Kind {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
}

/// One bar of a small chart: its length, and what the pointer says of it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Bar {
    /// Its length, in the measure's own unit; none for a day without a value.
    pub n: Option<f64>,
    /// The time it is of.
    pub when: String,
    /// Its number.
    pub said: String,
}

/// Everything the page Today shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Today {
    /// The time on the wall the numbers are of.
    pub as_of: String,
    /// How often the page asks again, in seconds.
    pub page_secs: u32,
    /// What is broken and what needs a look.
    pub headline: String,
    /// The worst of the boxes.
    pub tone: Tone,
    /// The sessions that run, are paused or ended.
    pub running: running::Running,
    /// The eight boxes.
    pub boxes: Vec<boxes::Box>,
    /// Where the tokens went.
    pub flow: flow::Flow,
    /// The operator's measures.
    pub operator: operator::Operator,
    /// Work by product and task.
    pub table: table::Table,
    /// How well the agents work.
    pub quality: quality::Quality,
    /// What was used.
    pub consumption: consumption::Consumption,
    /// How sessions fill their context.
    pub contexts: contexts::Contexts,
    /// What could be better.
    pub advice: Vec<advice::Advised>,
    /// What is not known of a product, and why.
    pub not_known: Vec<String>,
}

/// What every section is made from.
pub struct Page<'w, 'a> {
    /// The replies, turns and sessions.
    pub work: &'w Work<'a>,
    /// What is known of each product.
    pub grounds: &'w [Ground<'a>],
    /// The tasks.
    pub tasks: &'w [Task<'w, 'a>],
    /// How the reading goes.
    pub going: &'w Going,
}

/// The page at `now`.
#[must_use]
pub fn today(
    (now, zone): (DateTime<Utc>, Zone),
    (facts, going): (&Facts, &Going),
    outside: &Outside,
    params: &Params,
) -> Today {
    let work = Work::at((now, zone), facts, outside, params);
    let grounds = grounds(&work);
    let tasks = tasks(&work, &grounds);
    let from = Page {
        work: &work,
        grounds: &grounds,
        tasks: &tasks,
        going,
    };
    let boxes = boxes::boxes(&from);
    let (headline, tone) = boxes::headline(&boxes);
    Today {
        as_of: zone.wall(now).format("%H:%M").to_string(),
        page_secs: u32::try_from(params.page.as_secs()).unwrap_or(u32::MAX),
        headline,
        tone,
        running: running::running(&from),
        boxes,
        flow: flow::flow(&from),
        operator: operator::operator(&from),
        table: table::table(&from),
        quality: quality::quality(&from),
        consumption: consumption::consumption(&from),
        contexts: contexts::contexts(&from),
        advice: advice::advice(&from),
        not_known: not_known(&work, &grounds),
    }
}

/// The models of `replies` with their colours, the most tokens first.
fn legend<'r, 'a: 'r>(
    page: &Page<'_, '_>,
    replies: impl Iterator<Item = &'r Worked<'a>>,
) -> Vec<Kind> {
    let models = by_model(page, replies).into_iter();
    models
        .map(|(name, (colour, _))| Kind { name, colour })
        .collect()
}

/// The models of `replies`, each with its colour and the tokens it wrote, the
/// most first.
fn by_model<'r, 'a: 'r>(
    page: &Page<'_, '_>,
    replies: impl Iterator<Item = &'r Worked<'a>>,
) -> Vec<(String, (String, u64))> {
    let mut models: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for worked in replies {
        let label = labels::mind(page.work, &worked.mind);
        let part = models.entry(label.model).or_insert((label.colour, 0));
        part.1 += worked.reply.piece.tokens.written;
    }
    let mut models: Vec<_> = models.into_iter().collect();
    models.sort_by_key(|(_, (_, written))| std::cmp::Reverse(*written));
    models
}

/// What is not known: which product a folder is, then what of the products, one
/// line for each reason.
fn not_known(work: &Work<'_>, grounds: &[Ground<'_>]) -> Vec<String> {
    let folders = work
        .replies
        .iter()
        .flat_map(|worked| &worked.reply.piece.folders);
    let folders: BTreeSet<Text> = folders.cloned().collect();
    let unknown = work.outside.products.unknown(&folders);
    let some = (!unknown.is_empty()).then(|| {
        let folders = say::many(crate::len64(unknown.len()), "folder", "folders");
        format!(
            "The product of {folders} is not known yet: the work there stands under “No product”."
        )
    });
    let silent = work.outside.unanswered.iter().filter_map(|(folder, it)| {
        let (since, why) = it.failing.as_ref()?;
        Some(ground::stale(folder, *since, why, work))
    });
    let mut reasons: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for ground in grounds {
        for why in &ground.not_known {
            reasons.entry(why).or_default().push(&ground.product);
        }
    }
    let all = reasons
        .into_iter()
        .map(|(why, products)| format!("{}: {why}", products.join(", ")));
    some.into_iter().chain(silent).chain(all).collect()
}

#[cfg(test)]
#[path = "tests/today.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/today_sections.rs"]
mod section_tests;
