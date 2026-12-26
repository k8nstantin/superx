//! What was used: time, tokens and their estimated cost, by model, product,
//! task, session or hour, over a day, a week or thirty days.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{month, LAST_DAY, WEEK};
use crate::labels;
use crate::rates::Cost;
use crate::say::{percent, tokens, Amount};
use crate::sums::{share, Sum};
use crate::today::{flow::KINDS, running::thinking, Kind, Page, Part};
use crate::work::Worked;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Consumption {
    /// The ways the rows are made, in the order of the buttons.
    pub by: Vec<String>,
    /// The spans, in the order of the buttons.
    pub spans: Vec<Span>,
    /// The kinds of tokens and their colours, for the bars of the cost.
    pub kinds: Vec<Kind>,
}

/// One span of time.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Span {
    /// Its name.
    pub name: String,
    /// All that was used in it.
    pub whole: String,
    /// The tokens the costs leave out.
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
    pub read_said: String,
    /// The estimated cost; none when no rate is known.
    pub cost: Option<Amount>,
    /// Its parts by kind of token.
    pub cost_parts: Vec<Part>,
    /// The largest of them.
    pub cost_said: String,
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
    let kind = |(name, colour, ..): &(&str, &str, _, _)| Kind {
        name: (*name).to_string(),
        colour: (*colour).to_string(),
    };
    Consumption {
        by: WAYS.iter().map(|(_, name)| (*name).to_string()).collect(),
        spans: spans.map(|(name, from)| span(page, name, from)).to_vec(),
        kinds: KINDS.iter().map(kind).collect(),
    }
}

fn span(page: &Page<'_, '_>, name: &str, from: DateTime<Utc>) -> Span {
    let replies: Vec<&Worked<'_>> = page.work.since(from).collect();
    let sum = Sum::of(replies.iter().copied());
    let names = session_names(page);
    Span {
        name: name.to_string(),
        whole: format!(
            "{} of work, {} tokens written, {} read",
            Amount::time(sum.working_time()).short,
            tokens(sum.written),
            tokens(sum.read)
        ),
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
        let inner = inner.into_iter().map(|((name, colour), group)| {
            used(name, colour, &Sum::of(group.iter().copied()), Vec::new())
        });
        used(
            name,
            colour,
            &Sum::of(group.iter().copied()),
            inner.collect(),
        )
    };
    grouped(page, replies, by, names)
        .into_iter()
        .map(open)
        .collect()
}

/// `replies` by their keys: the hours in their order, all else by the estimated
/// cost, the largest first.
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
        let size = |group: &[&Worked<'_>]| {
            let sum = Sum::of(group.iter().copied());
            (sum.cost.total(), sum.written as f64)
        };
        groups.sort_by(|(_, a), (_, b)| {
            let (a, b) = (size(a), size(b));
            b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1))
        });
    }
    groups
}

/// The colours of the bars, those of the kinds of tokens: what a model makes,
/// what it thinks, and what is read or waited for.
const MADE: &str = "#8FB0FF";
const THOUGHT: &str = "#5B82F0";
const TAKEN: &str = "#4C64B4";

fn part(name: &str, colour: &str, amount: &Amount) -> Part {
    Part {
        n: amount.n,
        colour: colour.to_string(),
        hover: format!("{name}: {}", amount.short),
    }
}

fn used(name: String, colour: Option<String>, sum: &Sum, rows: Vec<Used>) -> Used {
    let (model, commands) = (Amount::time(sum.model_time), Amount::time(sum.command_time));
    let text = Amount::tokens(sum.written.saturating_sub(sum.thinking));
    let read = Amount::tokens(sum.read);
    let cost_part = |(name, colour, of, _): &(&str, &str, fn(&Cost) -> f64, _)| {
        part(name, colour, &Amount::cost(of(&sum.cost)))
    };
    let is_known = sum.cost.total() > 0.0 || sum.without_cost == 0;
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
        written: Amount::tokens(sum.written),
        written_parts: vec![
            part("Text and code", MADE, &text),
            part("Thinking", THOUGHT, &Amount::tokens(sum.thinking)),
        ],
        written_said: thinking(sum),
        read_parts: vec![part("Read", TAKEN, &read)],
        read,
        read_said: match sum.read.checked_div(sum.replies) {
            Some(each) => format!("{} for each reply", tokens(each)),
            None => String::new(),
        },
        cost: is_known.then(|| Amount::cost(sum.cost.total())),
        cost_said: largest(sum),
        cost_parts: KINDS.iter().map(cost_part).collect(),
        rows,
    }
}

/// `61% storing`: the largest part of a cost.
fn largest(sum: &Sum) -> String {
    let parts = [
        (sum.cost.storing, "storing"),
        (sum.cost.writing, "writing"),
        (sum.cost.thinking, "thinking"),
        (sum.cost.reading, "reading"),
    ];
    let of = parts.iter().max_by(|(a, _), (b, _)| a.total_cmp(b));
    let share = of.and_then(|(part, word)| Some((share(*part, sum.cost.total())?, word)));
    match share {
        Some((share, word)) => format!("{} {word}", percent(share)),
        None if sum.without_cost > 0 => "its rates are not known".to_string(),
        None => String::new(),
    }
}
