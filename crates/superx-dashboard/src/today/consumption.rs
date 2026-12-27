//! What was used: time, and tokens written, read and stored, by model,
//! product, task, session or hour, over a day, a week or thirty days.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{month, LAST_DAY, WEEK};
use crate::labels;
use crate::say::{percent, Amount, Size, Twice};
use crate::sums::{share, Both, Sum};
use crate::today::{flow, running::thinking, Kind, Page, Part};
use crate::work::Worked;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Consumption {
    /// The ways the rows are made, in the order of the buttons.
    pub by: Vec<String>,
    /// The spans, in the order of the buttons.
    pub spans: Vec<Span>,
    /// The kinds of tokens and their colours, for the bars.
    pub kinds: Vec<Kind>,
}

/// One span of time.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Span {
    /// Its name.
    pub name: String,
    /// All that was used in it.
    pub whole: Twice,
    /// The models that what is in one size leaves out.
    pub left_out: Option<String>,
    /// The rows, for each way of making them.
    pub tables: Vec<Vec<Used>>,
}

/// One row.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Used {
    /// Its name.
    pub name: String,
    /// The colour of a model; none for anything else.
    pub colour: Option<String>,
    /// Working time.
    pub time: Amount,
    /// Model time and command time.
    pub time_parts: Vec<Part>,
    /// What that is made of.
    pub time_said: String,
    /// Tokens written.
    pub written: Amount,
    /// Text and code, and thinking.
    pub written_parts: Vec<Part>,
    /// The share of thinking.
    pub written_said: String,
    /// Tokens read.
    pub read: Amount,
    /// The same, as the one part of its bar.
    pub read_parts: Vec<Part>,
    /// How many for each reply.
    pub read_said: Twice,
    /// Tokens put into the store.
    pub stored: Amount,
    /// The same, as the one part of its bar.
    pub stored_parts: Vec<Part>,
    /// Its share of the tokens read.
    pub stored_said: String,
    /// Its second level.
    pub rows: Vec<Used>,
}

/// What a row is made by: its name, and the colour of a model.
type Key = (String, Option<String>);

/// The ways the rows are made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Mind,
    Product,
    Task,
    Session,
    Hour,
}

const WAYS: [(By, &str); 5] = [
    (By::Mind, "Model and effort"),
    (By::Product, "Product"),
    (By::Task, "Task"),
    (By::Session, "Session"),
    (By::Hour, "Hour"),
];

pub(super) fn consumption(page: &Page<'_, '_>) -> Consumption {
    let now = page.work.now;
    let spans = [
        ("24 hours", now - LAST_DAY),
        ("7 days", now - WEEK),
        ("30 days", month(page.work.zone, now)),
    ];
    Consumption {
        by: WAYS.iter().map(|(_, name)| (*name).to_string()).collect(),
        spans: spans.map(|(name, from)| span(page, name, from)).to_vec(),
        kinds: flow::kinds(),
    }
}

fn span(page: &Page<'_, '_>, name: &str, from: DateTime<Utc>) -> Span {
    let replies: Vec<&Worked<'_>> = page.work.since(from).collect();
    let sum = Sum::of(replies.iter().copied());
    let names = session_names(page);
    let amount = |both: Both| page.work.amount(both);
    let (written, read) = (amount(sum.written_both()), amount(sum.read_both()));
    let stored = amount(sum.stored_both());
    let whole = |size: Size| {
        format!(
            "{} of work, {} tokens written, {} read, {} stored",
            Amount::time(sum.working_time()).short,
            size.of(&written),
            size.of(&read),
            size.of(&stored)
        )
    };
    Span {
        name: name.to_string(),
        whole: page.work.twice(whole),
        left_out: labels::left_out(page.work, &sum),
        tables: WAYS
            .iter()
            .map(|(by, _)| rows(page, &replies, *by, &names))
            .collect(),
    }
}

/// What each session is called.
type Names = BTreeMap<String, String>;

fn session_names(page: &Page<'_, '_>) -> Names {
    let name = |seen| labels::session(page.work, page.tasks, seen);
    let sessions = page.work.sessions.iter();
    sessions
        .map(|seen| (seen.name.to_string(), name(seen)))
        .collect()
}

fn key(page: &Page<'_, '_>, worked: &Worked<'_>, by: By, names: &Names) -> (String, Key) {
    let plain = |name: String| (name.clone(), (name, None));
    match by {
        By::Mind => {
            let label = labels::mind(page.work, &worked.mind);
            (label.whole(), (label.whole(), Some(label.colour)))
        }
        By::Product => plain(
            worked
                .place
                .product
                .as_deref()
                .unwrap_or(labels::NO_PRODUCT)
                .to_string(),
        ),
        By::Task => plain(labels::place(&worked.place)),
        By::Session => {
            let session = worked.session.to_string();
            let name = names
                .get(&session)
                .cloned()
                .unwrap_or_else(|| session.clone());
            (session, (name, None))
        }
        By::Hour => plain(format!("{:02}:00", page.work.zone.hour(worked.at()))),
    }
}

/// The rows of the first level, each opened to its second: a model to its
/// tasks, everything else to its models.
fn rows(page: &Page<'_, '_>, replies: &[&Worked<'_>], by: By, names: &Names) -> Vec<Used> {
    let second = if by == By::Mind { By::Task } else { By::Mind };
    let open = |((name, colour), group): (Key, Vec<&Worked<'_>>)| {
        let inner = grouped(page, &group, second, names);
        let inner = inner
            .into_iter()
            .map(|(key, group)| used(page, key, &Sum::of(group.iter().copied()), Vec::new()));
        let sum = Sum::of(group.iter().copied());
        used(page, (name, colour), &sum, inner.collect())
    };
    grouped(page, replies, by, names)
        .into_iter()
        .map(open)
        .collect()
}

/// `replies` by their keys: the hours in their order, all else by the tokens
/// written, the most first, and by those read where they are as many.
fn grouped<'r, 'a>(
    page: &Page<'_, '_>,
    replies: &[&'r Worked<'a>],
    by: By,
    names: &Names,
) -> Vec<(Key, Vec<&'r Worked<'a>>)> {
    let mut groups: BTreeMap<String, (Key, Vec<&'r Worked<'a>>)> = BTreeMap::new();
    for worked in replies {
        let (id, key) = key(page, worked, by, names);
        groups.entry(id).or_insert((key, Vec::new())).1.push(worked);
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    if by != By::Hour {
        groups.sort_by_cached_key(|(_, group)| {
            let sum = Sum::of(group.iter().copied());
            std::cmp::Reverse((sum.written, sum.read))
        });
    }
    groups
}

/// The colours of the bars, those of the kinds of tokens: what a model makes,
/// what it thinks, what is read or waited for, and what is stored.
const MADE: &str = flow::WRITING;
const THOUGHT: &str = flow::THINKING;
const TAKEN: &str = flow::READING;
const KEPT: &str = flow::STORING;

/// A part of a bar; of tokens, with the same in one size in its hover.
fn part(name: &str, colour: &str, amount: &Amount) -> Part {
    Part {
        n: amount.n,
        colour: colour.to_string(),
        hover: format!("{name}: {}{}", amount.short, amount.beside()),
    }
}

fn used(page: &Page<'_, '_>, (name, colour): Key, sum: &Sum, rows: Vec<Used>) -> Used {
    let amount = |both: Both| page.work.amount(both);
    let (model, commands) = (Amount::time(sum.model_time), Amount::time(sum.command_time));
    let (read, stored) = (amount(sum.read_both()), amount(sum.stored_both()));
    let each = sum.read.checked_div(sum.replies).map(|each| {
        let one = sum.one.read / sum.replies as f64;
        amount(sum.both(each, one))
    });
    Used {
        name,
        colour,
        time: Amount::time(sum.working_time()),
        time_said: if sum.command_time.is_zero() {
            "model only".to_string()
        } else {
            format!("{} model, {} commands", model.short, commands.short)
        },
        time_parts: vec![
            part("Model", MADE, &model),
            part("Commands", TAKEN, &commands),
        ],
        written: amount(sum.written_both()),
        written_parts: vec![
            part("Text and code", MADE, &amount(sum.text_both())),
            part("Thinking", THOUGHT, &amount(sum.thinking_both())),
        ],
        written_said: thinking(sum),
        read_parts: vec![part("Read", TAKEN, &read)],
        read_said: page.work.twice(|size| match &each {
            Some(each) => format!("{} for each reply", size.of(each)),
            None => String::new(),
        }),
        read,
        stored_parts: vec![part("Stored", KEPT, &stored)],
        stored_said: match share(sum.stored as f64, sum.read as f64) {
            Some(part) => format!("{} of what was read", percent(part)),
            None => String::new(),
        },
        stored,
        rows,
    }
}
