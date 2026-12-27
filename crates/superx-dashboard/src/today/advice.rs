//! "What could be better": fixed sentences, each shown only when its condition
//! holds, filled with numbers, in one fixed order.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{month, LAST_DAY, WEEK};
use crate::facts::{Act, Text};
use crate::labels;
use crate::say::{count, many, tokens, Size, Twice};
use crate::sums::{Both, Sum};
use crate::tasks::Task;
use crate::today::{boxes::spent, contexts, Page};
use crate::work::{Seen, Worked};

/// One sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Advised {
    /// What it is about.
    pub title: String,
    /// Its tokens or its time.
    pub amount: Twice,
    /// What was seen, and what to try.
    pub text: Twice,
    /// What the operator wrote then, as written.
    pub quote: Option<String>,
}

pub(super) fn advice(page: &Page<'_, '_>) -> Vec<Advised> {
    let sessions = page.work.sessions.iter();
    let mut all: Vec<Advised> = Vec::new();
    all.extend(page.tasks.iter().filter_map(|task| taken_out(page, task)));
    all.extend(sessions.filter_map(|seen| filled_again(page, seen)));
    all.extend(after_a_pause(page));
    all.extend(long_contexts(page));
    all.extend(waits_on_commands(page));
    all
}

/// The same words in both sizes: a sentence without a number of tokens.
fn plain(text: String) -> Twice {
    Twice {
        one: None,
        counted: text,
    }
}

/// The replies of the last day.
fn new<'w, 'a>(page: &Page<'w, 'a>) -> impl Iterator<Item = &'w Worked<'a>> {
    page.work.since(page.work.now - LAST_DAY)
}

/// A task all of whose landings were taken out in the last day.
fn taken_out(page: &Page<'_, '_>, task: &Task<'_, '_>) -> Option<Advised> {
    let out: Option<Vec<DateTime<Utc>>> =
        task.standing.landed.iter().map(|(_, out)| *out).collect();
    let out = out?
        .into_iter()
        .max()
        .filter(|out| page.work.now - *out <= LAST_DAY)?;
    let (landed, _) = task.standing.landed.last()?;
    let brought = task.landings.iter().filter(|landing| !landing.takes_out);
    let lines: u64 = brought.map(|landing| landing.added).sum();
    let sum = spent(task);
    let written = page.work.amount(sum.written_both());
    let read = page.work.amount(sum.read_both());
    let time = |at: DateTime<Utc>| page.work.zone.wall(at).format("%H:%M").to_string();
    let is_of = |session| task.replies.iter().any(|worked| worked.session == session);
    let mut turns = page.work.turns.iter().rev().filter(|turn| turn.at <= out);
    let last = turns.find(|turn| is_of(turn.session));
    Some(Advised {
        title: "Work that was taken out again".to_string(),
        amount: page.work.twice(|size| {
            format!(
                "{} tokens written, {} read",
                size.of(&written),
                size.of(&read)
            )
        }),
        text: plain(format!(
            "{} landed {} lines at {}; all of it was taken out at {}.",
            task.label(),
            count(lines),
            time(*landed),
            time(out)
        )),
        quote: last.map(|turn| turn.text.to_string()),
    })
}

/// A session whose context was emptied often in the last day.
fn filled_again(page: &Page<'_, '_>, seen: &Seen<'_>) -> Option<Advised> {
    let times = contexts::emptied(page, seen);
    if times < page.work.params.advice.emptied_times.max(1) {
        return None;
    }
    let replies = contexts::new_replies(page, seen);
    let sum = Sum::of(replies.iter().copied());
    let stored = page.work.amount(sum.stored_both());
    let name = labels::session(page.work, page.tasks, seen);
    let file = one_file(&replies).map(|(file, reads)| {
        format!(
            " Most of what it read is {file}, in {}. A session that needs one part should load one part.",
            many(reads, "read", "reads")
        )
    });
    let text = |size: Size| {
        format!(
            "{name} filled its context {} in {} and stored {} tokens.{}",
            many(times, "time", "times"),
            many(sum.replies, "reply", "replies"),
            size.of(&stored),
            file.as_deref().unwrap_or("")
        )
    };
    Some(Advised {
        title: "Filling a context again and again".to_string(),
        amount: page
            .work
            .twice(|size| format!("{} tokens stored", size.of(&stored))),
        text: page.work.twice(text),
        quote: None,
    })
}

/// The file that is half or more of the text that reading put into a context,
/// and in how many reads.
fn one_file(replies: &[&Worked<'_>]) -> Option<(String, u64)> {
    let mut files: BTreeMap<&Text, (u64, u64)> = BTreeMap::new();
    let mut all = 0_u64;
    for called in replies.iter().flat_map(|worked| &worked.calls) {
        let is_read = called.asked.act == Act::Read;
        let Some((file, done)) = called
            .asked
            .file
            .as_ref()
            .zip(called.done)
            .filter(|_| is_read)
        else {
            continue;
        };
        let (chars, reads) = files.entry(file).or_default();
        *chars += done.chars;
        *reads += 1;
        all += done.chars;
    }
    let (file, (chars, reads)) = files.into_iter().max_by_key(|(_, (chars, _))| *chars)?;
    let name = file.rsplit('/').next().unwrap_or(file).to_string();
    (all > 0 && chars.saturating_mul(2) >= all).then_some((name, reads))
}

/// Replies that came long after the one before and stored much again.
fn after_a_pause(page: &Page<'_, '_>) -> Option<Advised> {
    let advice = page.work.params.advice;
    let from = month(page.work.zone, page.work.now);
    let is_long =
        |span: TimeDelta| span.num_seconds() > i64::try_from(advice.pause_secs).unwrap_or(i64::MAX);
    let mut back: Vec<&Worked<'_>> = Vec::new();
    for seen in &page.work.sessions {
        let own = page
            .work
            .replies_of(seen)
            .iter()
            .filter(|w| w.reply.piece.helper.is_none());
        let own: Vec<&Worked<'_>> = own.collect();
        let pairs = own.iter().zip(own.iter().skip(1));
        let late = pairs.filter(|(before, after)| is_long(after.at() - before.reply.last));
        let late = late.map(|(_, after)| *after);
        back.extend(late.filter(|w| {
            w.at() >= from && w.reply.piece.tokens.stored() > advice.stored_again_tokens
        }));
    }
    let since = page.work.now - LAST_DAY;
    let sum = Sum::of(back.iter().copied().filter(|worked| worked.at() >= since));
    let stored = page.work.amount(sum.stored_both());
    (sum.replies > 0).then(|| Advised {
        title: "Coming back after more than an hour".to_string(),
        amount: page
            .work
            .twice(|size| format!("{} tokens stored again in 24 hours", size.of(&stored))),
        text: plain(format!(
            "{} in 30 days. Empty the context before a long break.",
            many(crate::len64(back.len()), "time", "times")
        )),
        quote: None,
    })
}

/// Tokens read above a size in one reply, in the last day.
fn long_contexts(page: &Page<'_, '_>) -> Option<Advised> {
    let limit = page.work.params.advice.read_above_tokens;
    let mut above = Both::default();
    let mut replies = 0_u64;
    let mut sessions = BTreeSet::new();
    for worked in new(page) {
        let more = worked.reply.piece.tokens.read().saturating_sub(limit);
        if more > 0 {
            above.add(more, worked.scale);
            replies += 1;
            sessions.insert(worked.session);
        }
    }
    if above.n == 0 {
        return None;
    }
    let above = page.work.amount(above);
    let amount = |size: Size| {
        format!(
            "{} tokens read above {} in 24 hours",
            size.of(&above),
            tokens(limit)
        )
    };
    Some(Advised {
        title: "Long contexts".to_string(),
        amount: page.work.twice(amount),
        text: plain(format!(
            "In {} of {}.",
            many(replies, "reply", "replies"),
            many(crate::len64(sessions.len()), "session", "sessions")
        )),
        quote: None,
    })
}

/// Products whose commands ran longer than their models worked.
fn waits_on_commands(page: &Page<'_, '_>) -> Vec<Advised> {
    let mut products: BTreeMap<&Text, Sum> = BTreeMap::new();
    for worked in page.work.since(page.work.now - WEEK) {
        if let Some(product) = &worked.place.product {
            products.entry(product).or_default().add(worked);
        }
    }
    let hours = |span: TimeDelta| span.as_seconds_f64() / 3600.0;
    let least = page.work.params.advice.commands_hours;
    let waits = products
        .into_iter()
        .filter(|(_, sum)| sum.command_time > sum.model_time && hours(sum.command_time) >= least);
    let mut waits: Vec<(&Text, Sum)> = waits.collect();
    waits.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.command_time));
    let advised = waits.into_iter().map(|(product, sum)| Advised {
        title: format!("{product} waits on its commands"),
        amount: plain(format!("{:.0} h in 7 days", hours(sum.command_time))),
        text: plain(format!(
            "They ran {:.1} hours, the models worked {:.1}.",
            hours(sum.command_time),
            hours(sum.model_time)
        )),
        quote: None,
    });
    advised.collect()
}
