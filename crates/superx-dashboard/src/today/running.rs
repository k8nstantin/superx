//! The sessions that run and those that are paused, a tile each, and those
//! that ended in the last day.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{CARD_BAR, CARD_SPAN, LAST_DAY, LEAST_REPLIES};
use crate::doors::Door;
use crate::facts::Act;
use crate::labels;
use crate::say::{self, percent, when, Amount};
use crate::states::State;
use crate::sums::Sum;
use crate::talk;
use crate::tasks::Task;
use crate::today::{Bar, Page};
use crate::work::{Called, Place, Seen, Work};

/// The section "Running now".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Running {
    /// A tile for each session that runs, then each that is paused.
    pub cards: Vec<Card>,
    /// What the one tile says when none runs or is paused.
    pub none: Option<String>,
    /// Those that ended in the last day.
    pub ended: Vec<Ended>,
}

/// One session that has not ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Card {
    /// Its name, `AGENT/KEY`.
    pub session: String,
    /// Whether it runs.
    pub state: State,
    /// How long ago its last line was.
    pub ago: String,
    /// Its product.
    pub product: String,
    /// Its task; none on the main line or without a branch.
    pub key: Option<String>,
    /// What it does now, its task with what that is about, and its branch.
    pub hover: String,
    /// What a click opens: its conversation, at its newest line.
    pub opens: Door,
    /// Its replies, a bar for each five minutes of the last two hours.
    pub bars: Vec<Bar>,
    /// Its model.
    pub model: String,
    /// Its model's colour.
    pub colour: String,
    /// `high effort`.
    pub effort: Option<String>,
    /// Tokens written.
    pub written: Amount,
    /// The share of thinking.
    pub thinking: String,
    /// The same as a share of 1, for its bar; none when it is not captured.
    pub thinking_at: Option<f64>,
    /// Working time.
    pub time: Amount,
    /// How many replies.
    pub replies: String,
    /// Its context, as a share of 1 of what the model takes.
    pub context: Option<f64>,
    /// Its context in words.
    pub context_said: String,
}

/// One session that ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Ended {
    /// Its name.
    pub session: String,
    /// Where its conversation is.
    pub opens: String,
    /// Its product.
    pub product: String,
    /// Its branch and its last reply.
    pub line: String,
}

pub(super) fn running(page: &Page<'_, '_>) -> Running {
    let work = page.work;
    let mut open: Vec<&Seen<'_>> = work
        .sessions
        .iter()
        .filter(|s| s.state != State::Ended)
        .collect();
    // Those that run, then those that are paused; in each the one that began
    // first, so that a tile keeps its place while its session goes on.
    let began = |seen: &Seen<'_>| {
        let first = work.replies_of(seen).first();
        first.map_or(seen.last.at, |worked| worked.at())
    };
    open.sort_by_key(|seen| (seen.state, began(seen), seen.name.to_string()));
    let last = work.sessions.iter().map(|seen| seen.last.at).max();
    let none = open.is_empty().then(|| match last {
        Some(at) => format!(
            "No session runs or is paused. The last one ended {}.",
            when(at, work.now, work.zone)
        ),
        None => "No session runs or is paused.".to_string(),
    });
    Running {
        none,
        cards: open.into_iter().map(|seen| card(page, seen)).collect(),
        ended: ended(work),
    }
}

/// The sessions that ended in the last day, the last one first.
pub(crate) fn ended(work: &Work<'_>) -> Vec<Ended> {
    let is_new = |seen: &&Seen<'_>| {
        seen.state == State::Ended
            && work.now - seen.last.at <= LAST_DAY
            && work.replies_of(seen).len() >= LEAST_REPLIES
    };
    let mut ended: Vec<&Seen<'_>> = work.sessions.iter().filter(is_new).collect();
    ended.sort_by_key(|seen| std::cmp::Reverse(seen.last.at));
    ended.into_iter().map(|seen| gone(work, seen)).collect()
}

fn gone(work: &Work<'_>, seen: &Seen<'_>) -> Ended {
    let (place, branch) = labels::session_place(work, seen);
    let replies = work.replies_of(seen).iter();
    let last = replies.map(|worked| worked.reply.last).max();
    let last = work.zone.wall(last.unwrap_or(seen.last.at)).format("%H:%M");
    Ended {
        session: seen.name.to_string(),
        opens: talk::address(seen.name),
        product: labels::product(&place),
        line: match branch {
            Some(branch) => format!("{branch}, last reply {last}"),
            None => format!("last reply {last}"),
        },
    }
}

fn card(page: &Page<'_, '_>, seen: &Seen<'_>) -> Card {
    let work = page.work;
    let last = work.last_own(seen);
    let place = last.map_or_else(Place::default, |last| last.place.clone());
    let sum = Sum::of(work.replies_of(seen));
    let mind = last.map(|last| labels::mind(work, &last.mind));
    let (context, context_said) = context(work, seen).unwrap_or((None, "none yet".to_string()));
    Card {
        session: seen.name.to_string(),
        state: seen.state,
        ago: format!("{} ago", say::time(work.now - seen.last.at)),
        product: labels::product(&place),
        key: place.task.as_ref().map(ToString::to_string),
        hover: hover(work, page.tasks, seen),
        opens: Door::talk(seen.name),
        bars: bars(
            work.replies_of(seen).iter().map(|worked| worked.at()),
            work.now,
        ),
        model: mind
            .as_ref()
            .map_or_else(|| "No reply yet".to_string(), |mind| mind.model.clone()),
        colour: mind
            .as_ref()
            .map_or_else(|| labels::NO_ROW.to_string(), |mind| mind.colour.clone()),
        effort: mind
            .and_then(|mind| mind.effort)
            .map(|effort| format!("{effort} effort")),
        written: work.amount(sum.written_both()),
        thinking: thinking(&sum),
        thinking_at: sum.thinking_share(),
        time: Amount::time(sum.working_time()),
        replies: say::many(sum.replies, "reply", "replies"),
        context,
        context_said,
    }
}

/// What a session does now, its task with what that is about, and its branch,
/// each on a line.
pub(crate) fn hover(work: &Work<'_>, tasks: &[Task<'_, '_>], seen: &Seen<'_>) -> String {
    let last = work.last_own(seen);
    let place = last.map_or_else(Place::default, |last| last.place.clone());
    let title = labels::task_at(tasks, &place).and_then(|task| task.title.clone());
    let task = match (&place.task, title) {
        (Some(key), Some(title)) => format!("{key}, {title}"),
        (Some(key), None) => key.to_string(),
        (None, _) => "No task".to_string(),
    };
    let doing = doing(work, seen);
    match last.and_then(|last| last.reply.piece.branch.as_deref()) {
        Some(branch) => format!("{doing}\n{task}\n{branch}"),
        None => format!("{doing}\n{task}"),
    }
}

/// `56% thinking`.
pub(crate) fn thinking(sum: &Sum) -> String {
    match sum.thinking_share() {
        Some(share) => format!("{} thinking", percent(share)),
        None => "thinking not captured".to_string(),
    }
}

/// The context of the last reply: its share of what the model takes, when that
/// is known, and in words.
pub(crate) fn context(work: &Work<'_>, seen: &Seen<'_>) -> Option<(Option<f64>, String)> {
    let last = work.last_own(seen)?;
    let read = last.reply.piece.tokens.read();
    let takes = work
        .model(last.mind.model.as_deref())
        .and_then(|model| model.context);
    let share = takes.map(|takes| read as f64 / takes as f64);
    Some((
        share,
        share.map_or_else(
            || say::tokens(read),
            |share| format!("{:.0}%", share * 100.0),
        ),
    ))
}

/// What a session does now.
fn doing(work: &Work<'_>, seen: &Seen<'_>) -> String {
    if seen.state == State::Ended {
        return "Ended".to_string();
    }
    if seen.state == State::Paused {
        let waits = seen.last.turn_ended || seen.last.asks;
        return if waits { "Waiting for you" } else { "Quiet" }.to_string();
    }
    let open = work.open_calls(seen);
    let Some(last) = open.last() else {
        return "Writing".to_string();
    };
    let file = |called: &Called<'_>| {
        let path = called.asked.file.as_deref()?;
        Some(path.rsplit('/').next().unwrap_or(path).to_string())
    };
    match last.asked.act {
        Act::Run => match &last.asked.said {
            Some(said) => format!("Running a command: {said}"),
            None => "Running a command".to_string(),
        },
        Act::Edit => format!(
            "Editing {}",
            file(last).unwrap_or_else(|| "a file".to_string())
        ),
        Act::Read => {
            let reads = open.iter().filter(|called| called.asked.act == Act::Read);
            let files: Vec<String> = reads.filter_map(file).collect();
            format!("Reading {}", files.join(", "))
        }
        Act::Other => format!("Using {}", last.asked.tool),
    }
}

/// How many of `times` are in each five minutes of the two hours before `now`,
/// the oldest first.
fn bars(times: impl Iterator<Item = DateTime<Utc>>, now: DateTime<Utc>) -> Vec<Bar> {
    let ago: Vec<TimeDelta> = times
        .map(|at| now - at)
        .filter(|ago| *ago < CARD_SPAN)
        .collect();
    let mut bars = Vec::new();
    let mut to = CARD_SPAN;
    while to > TimeDelta::zero() {
        let from = to - CARD_BAR;
        let replies = ago.iter().filter(|ago| from <= **ago && **ago < to).count();
        let said = say::many(crate::len64(replies), "reply", "replies");
        bars.push(Bar {
            n: Some(replies as f64),
            when: format!("{} to {} minutes ago", from.num_minutes(), to.num_minutes()),
            said,
        });
        to = from;
    }
    bars
}
