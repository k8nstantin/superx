//! "What could be better": fixed sentences, each shown only when its condition
//! holds, filled with numbers.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{month, LAST_DAY, WEEK};
use crate::facts::{Act, Text};
use crate::labels;
use crate::rates::{Cost, Model};
use crate::say::{cost, count, many, tokens, Amount};
use crate::sums::{share, Sum};
use crate::tasks::Task;
use crate::today::{boxes::spent, contexts, Page};
use crate::work::{Place, Seen, Worked};

/// One sentence.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Advised {
    /// What it is about.
    pub title: String,
    /// Its tokens or its time.
    pub amount: String,
    /// Its estimated cost; none for one that costs time alone.
    pub cost: Option<Amount>,
    /// That cost in words.
    pub cost_said: String,
    /// What was seen, and what to try.
    pub text: String,
    /// What the operator wrote then, as written.
    pub quote: Option<String>,
}

pub(super) fn advice(page: &Page<'_, '_>) -> Vec<Advised> {
    let mut all: Vec<Advised> = another_model(page).into_iter().collect();
    all.extend(page.tasks.iter().filter_map(|task| taken_out(page, task)));
    all.extend(
        page.work
            .sessions
            .iter()
            .filter_map(|seen| filled_again(page, seen)),
    );
    all.extend(after_a_pause(page));
    all.extend(long_contexts(page));
    all.extend(waits_on_commands(page));
    let size = |one: &Advised| one.cost.as_ref().map_or(-1.0, |cost| cost.n);
    all.sort_by(|a, b| size(b).total_cmp(&size(a)));
    all
}

fn made(title: String, amount: String, usd: f64, text: String) -> Advised {
    Advised {
        title,
        amount,
        cost: Some(Amount::cost(usd)),
        cost_said: format!("Estimated cost {}", cost(usd)),
        text,
        quote: None,
    }
}

/// The replies of the last day, and those of its own agent in each session.
fn new<'w, 'a>(page: &Page<'w, 'a>) -> impl Iterator<Item = &'w Worked<'a>> {
    page.work.since(page.work.now - LAST_DAY)
}

/// The task whose tokens would have cost the least on the other model its own
/// model's row names.
fn another_model(page: &Page<'_, '_>) -> Option<Advised> {
    struct Compared<'m> {
        model: &'m Model,
        other: &'m Model,
        sum: Sum,
        instead: Cost,
    }
    let mut tasks: BTreeMap<(&Place, &str), Compared<'_>> = BTreeMap::new();
    for worked in new(page).filter(|worked| worked.place.task.is_some()) {
        let Some(model) = page.work.model(worked.mind.model.as_deref()) else {
            continue;
        };
        let Some(other) = page.work.model(model.other.as_deref()) else {
            continue;
        };
        let compared = tasks.entry((&worked.place, &model.id)).or_insert(Compared {
            model,
            other,
            sum: Sum::default(),
            instead: Cost::default(),
        });
        compared.sum.add(worked);
        compared.instead += other.cost(worked.at(), &worked.reply.piece.tokens);
    }
    let saved = |one: &Compared<'_>| one.sum.cost.total() - one.instead.total();
    let largest = tasks
        .iter()
        .max_by(|(_, a), (_, b)| saved(a).total_cmp(&saved(b)));
    let ((place, _), one) =
        largest.filter(|(_, one)| saved(one) >= page.work.params.advice.min_usd)?;
    let (usd, instead) = (one.sum.cost.total(), one.instead.total());
    let mut advised = made(
        format!("{} on {}", one.model.name, labels::place(place)),
        format!(
            "{} tokens in 24 hours",
            tokens(one.sum.written + one.sum.read)
        ),
        usd,
        "It may need more or fewer tokens for this work, so try it on one part first.".to_string(),
    );
    advised.cost_said.push_str(&format!(
        "; the same tokens on {}, {}",
        one.other.name,
        cost(instead)
    ));
    Some(advised)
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
    let before = task
        .replies
        .iter()
        .copied()
        .filter(|worked| worked.at() <= out);
    let usd = Sum::of(before).cost.total();
    let time = |at: DateTime<Utc>| page.work.zone.wall(at).format("%H:%M").to_string();
    let mut advised = made(
        "Work that was taken out again".to_string(),
        format!("{} tokens written", tokens(spent(task))),
        usd,
        format!(
            "{} landed {} lines at {}; all of it was taken out at {}.",
            task.label(),
            count(lines),
            time(*landed),
            time(out)
        ),
    );
    advised.cost_said.push_str(" with what was read");
    let is_of = |session| task.replies.iter().any(|worked| worked.session == session);
    let mut turns = page.work.turns.iter().rev().filter(|turn| turn.at <= out);
    let last = turns.find(|turn| is_of(turn.session));
    advised.quote = last.map(|turn| turn.text.to_string());
    Some(advised)
}

/// A session whose context was emptied often in the last day.
fn filled_again(page: &Page<'_, '_>, seen: &Seen<'_>) -> Option<Advised> {
    let times = contexts::emptied(page, seen);
    if times < page.work.params.advice.emptied_times.max(1) {
        return None;
    }
    let replies = contexts::new_replies(page, seen);
    let sum = Sum::of(replies.iter().copied());
    let name = labels::session(page.work, page.tasks, seen);
    let mut text = format!(
        "{name} filled its context {} in {} and stored {} tokens.",
        many(times, "time", "times"),
        many(sum.replies, "reply", "replies"),
        tokens(sum.stored)
    );
    if let Some((file, reads)) = one_file(&replies) {
        text.push_str(&format!(
            " Most of what it read is {file}, in {}. A session that needs one part should load one part.",
            many(reads, "read", "reads")
        ));
    }
    let amount = format!("{} tokens stored", tokens(sum.stored));
    Some(made(
        "Filling a context again and again".to_string(),
        amount,
        sum.cost.storing,
        text,
    ))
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
    (sum.replies > 0).then(|| {
        made(
            "Coming back after more than an hour".to_string(),
            format!("{} tokens stored again in 24 hours", tokens(sum.stored)),
            sum.cost.storing,
            format!(
                "{} in 30 days. Empty the context before a long break.",
                many(crate::len64(back.len()), "time", "times")
            ),
        )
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
        amount: format!("{:.0} h in 7 days", hours(sum.command_time)),
        cost: None,
        cost_said: "Time, not tokens".to_string(),
        text: format!(
            "They ran {:.1} hours, the models worked {:.1}.",
            hours(sum.command_time),
            hours(sum.model_time)
        ),
        quote: None,
    });
    advised.collect()
}

/// Tokens read above a size in one reply, and what emptying costs instead.
fn long_contexts(page: &Page<'_, '_>) -> Option<Advised> {
    let limit = page.work.params.advice.read_above_tokens;
    let (mut above, mut usd) = (0_u64, 0.0);
    for worked in new(page) {
        let read = worked.reply.piece.tokens.read();
        let more = read.saturating_sub(limit);
        above += more;
        let part = share(more as f64, read as f64).unwrap_or(0.0);
        usd += worked.cost.map_or(0.0, |cost| cost.reading * part);
    }
    if above == 0 {
        return None;
    }
    let mut again: Vec<f64> = Vec::new();
    for seen in &page.work.sessions {
        let replies = contexts::new_replies(page, seen);
        for at in &seen.facts.emptied {
            let next = replies.partition_point(|worked| worked.at() < *at);
            let is_new = page.work.now - *at <= LAST_DAY;
            let cost = replies
                .get(next)
                .filter(|_| is_new)
                .and_then(|worked| worked.cost);
            again.extend(cost.map(|cost| cost.storing));
        }
    }
    let each = share(again.iter().sum(), again.len() as f64);
    let text = match each {
        Some(each) => format!(
            "Emptying a context and storing it again cost {} each time.",
            cost(each)
        ),
        None => "No context was emptied in that time.".to_string(),
    };
    let amount = format!(
        "{} tokens read above {} in 24 hours",
        tokens(above),
        tokens(limit)
    );
    Some(made("Long contexts".to_string(), amount, usd, text))
}
