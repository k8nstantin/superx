//! Work by product and task: each task with its stage, who is on it, its
//! tokens, whether it was checked and what stayed; and in it its branches and
//! their sessions.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::board::{month, LAST_DAY, TASKS, WEEK};
use crate::hub::Became;
use crate::labels;
use crate::say::{self, change, count, many, when, Amount, Twice};
use crate::stage::Stage;
use crate::states::State;
use crate::sums::Sum;
use crate::tasks::{what_it_does, Checked, Task};
use crate::today::{by_model, legend, running::thinking, Kind, Page, Part, Tone};
use crate::work::{Mind, Worked};

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Table {
    /// The products with a task, each with its tasks.
    pub products: Vec<Product>,
    /// The words of the button for the tasks after the first ten; none when
    /// there are no more.
    pub more: Option<String>,
    /// The models that are in it.
    pub legend: Vec<Kind>,
}

/// One product.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Product {
    /// Its name.
    pub name: String,
    /// Its tokens today and who is on it.
    pub line: Twice,
    /// Its tasks.
    pub tasks: Vec<Row>,
}

/// One task.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Row {
    /// Whether it is among the first ten.
    pub is_first: bool,
    /// Its issue's number or key, or its branch.
    pub key: String,
    /// What it is about.
    pub title: Option<String>,
    /// Where it stands.
    pub stage: String,
    /// When it came to that.
    pub since: String,
    /// The state of who is on it; none when nobody is.
    pub state: Option<State>,
    /// The models.
    pub minds: String,
    /// What they do.
    pub does: String,
    /// Tokens written in 30 days.
    pub written: Amount,
    /// Those of today, in words.
    pub today: Twice,
    /// The tokens by model.
    pub parts: Vec<Part>,
    /// Whether it was checked.
    pub checked: Tone,
    /// How that came out.
    pub checked_said: String,
    /// The lines that stayed; a dash when nothing landed.
    pub stayed: String,
    /// What came and went.
    pub lines: String,
    /// Its branches.
    pub branches: Vec<Branch>,
}

/// One branch of a task.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Branch {
    /// Its name, or the session's, and what was done on it.
    pub name: String,
    /// What was done.
    pub does: String,
    /// The state of who is on it; none when nobody is.
    pub state: Option<State>,
    /// The models.
    pub minds: String,
    /// Tokens written, and read.
    pub tokens: Twice,
    /// The share of thinking.
    pub thinking: String,
    /// How many replies.
    pub replies: String,
    /// Its sessions.
    pub sessions: Vec<Branch>,
}

pub(super) fn table(page: &Page<'_, '_>) -> Table {
    let work = page.work;
    let since = work.now - WEEK;
    let is_new = |task: &&Task<'_, '_>| {
        let is_open = task
            .pulls
            .iter()
            .any(|pull| matches!(pull.is, Became::Open { .. }));
        is_open || task.latest().is_some_and(|at| at >= since)
    };
    let mut tasks: Vec<&Task<'_, '_>> = page.tasks.iter().filter(is_new).collect();
    let rank = |task: &Task<'_, '_>| {
        let runs = task.standing.state == Some(State::Running);
        (!runs, task.stage() != Stage::WaitingForYou)
    };
    tasks.sort_by_key(|task| (rank(task), std::cmp::Reverse(task.latest())));
    let more = tasks.len().saturating_sub(TASKS);
    let mut products: Vec<Product> = Vec::new();
    for (place, task) in tasks.iter().enumerate() {
        let row = row(page, task, place < TASKS);
        match products
            .iter_mut()
            .find(|product| *product.name == *task.product)
        {
            Some(product) => product.tasks.push(row),
            None => products.push(Product {
                name: task.product.to_string(),
                line: product_line(page, &task.product),
                tasks: vec![row],
            }),
        }
    }
    let from = month(page.work.zone, page.work.now);
    let replies = tasks.iter().flat_map(|task| task.replies.iter().copied());
    Table {
        products,
        more: (more > 0).then(|| {
            format!(
                "Show {}",
                many(crate::len64(more), "more task", "more tasks")
            )
        }),
        legend: legend(page, replies.filter(|worked| worked.at() >= from)),
    }
}

/// `751k tokens today, 1 agent running, of which 74k with no task`.
fn product_line(page: &Page<'_, '_>, product: &str) -> Twice {
    let new = || {
        let since = page.work.since(page.work.now - LAST_DAY);
        since.filter(|worked| worked.place.product.as_deref() == Some(product))
    };
    let loose = Sum::of(new().filter(|worked| worked.place.task.is_none()));
    let all = page.work.amount(Sum::of(new()).written_both());
    let loose = Some(page.work.amount(loose.written_both())).filter(|loose| loose.n > 0.0);
    let running = page.work.sessions.iter().filter(|seen| {
        let last = page.work.last_own(seen);
        let at = last.and_then(|last| last.place.product.as_deref());
        seen.state == State::Running && at == Some(product)
    });
    let running = match running.count() {
        0 => String::new(),
        1 => ", 1 agent running".to_string(),
        n => format!(", {n} agents running"),
    };
    page.work.twice(|size| {
        let loose = loose.as_ref().map_or_else(String::new, |loose| {
            format!(", of which {} with no task", size.of(loose))
        });
        format!("{} tokens in 24 hours{loose}{running}", size.of(&all))
    })
}

/// Tokens written by model, the most first.
fn parts<'r, 'a: 'r>(
    page: &Page<'_, '_>,
    replies: impl Iterator<Item = &'r Worked<'a>>,
) -> Vec<Part> {
    let part = |(model, (colour, sum)): (String, (String, Sum))| {
        let written = page.work.amount(sum.written_both());
        Part {
            n: written.n,
            colour,
            hover: format!(
                "{model}: {} tokens written{}",
                written.short,
                written.beside()
            ),
        }
    };
    by_model(page, replies).into_iter().map(part).collect()
}

/// The models and efforts of `replies`, the most tokens first.
fn minds(page: &Page<'_, '_>, replies: &[&Worked<'_>]) -> String {
    let mut minds: BTreeMap<&Mind, u64> = BTreeMap::new();
    for worked in replies {
        *minds.entry(&worked.mind).or_default() += worked.reply.piece.tokens.written;
    }
    let mut minds: Vec<_> = minds.into_iter().collect();
    minds.sort_by_key(|(_, written)| std::cmp::Reverse(*written));
    let names = minds
        .iter()
        .map(|(mind, _)| labels::mind(page.work, mind).whole());
    let mut seen = BTreeSet::new();
    let names: Vec<String> = names.filter(|name| seen.insert(name.clone())).collect();
    names.join("; ")
}

fn row(page: &Page<'_, '_>, task: &Task<'_, '_>, is_first: bool) -> Row {
    let work = page.work;
    let clock = say::Clock {
        now: work.now,
        zone: work.zone,
    };
    let from = month(work.zone, work.now);
    let new: Vec<&Worked<'_>> = task
        .replies
        .iter()
        .copied()
        .filter(|w| w.at() >= from)
        .collect();
    let today = Sum::of(
        new.iter()
            .copied()
            .filter(|w| work.now - w.at() <= LAST_DAY),
    );
    let today = work.amount(today.written_both());
    let (checked, checked_said) = checked(page, task);
    let (stayed, lines) = lines(task);
    Row {
        is_first,
        key: task.key.to_string(),
        title: task.title.clone(),
        stage: task.stage().words().to_string(),
        since: task.standing.since(clock),
        state: task.standing.state,
        minds: minds(page, &new),
        does: if new.is_empty() {
            "No session is captured".to_string()
        } else {
            what_it_does(&new, work.params)
        },
        written: work.amount(Sum::of(new.iter().copied()).written_both()),
        today: work.twice(|size| {
            if today.n > 0.0 {
                format!("{} in 24 hours", size.of(&today))
            } else {
                "none in 24 hours".to_string()
            }
        }),
        parts: parts(page, new.iter().copied()),
        checked,
        checked_said,
        stayed,
        lines,
        branches: branches(page, &new),
    }
}

/// `7 of 7 checks passed`, `3 of 58 tests failed`, `No test run found`.
fn checked(page: &Page<'_, '_>, task: &Task<'_, '_>) -> (Tone, String) {
    match task.checked(page.work.params) {
        Checked::Checks(checks) if checks.failed > 0 => (
            Tone::Bad,
            format!("{} of {} checks failed", checks.failed, checks.all()),
        ),
        Checked::Checks(checks) if checks.running > 0 => (
            Tone::Look,
            format!("{} of {} checks under way", checks.running, checks.all()),
        ),
        Checked::Checks(checks) => (
            Tone::Good,
            format!("{} of {} checks passed", checks.passed, checks.all()),
        ),
        Checked::Tests(tests, at) => {
            let at = when(at, page.work.now, page.work.zone);
            if tests.failed > 0 {
                let all = tests.passed + tests.failed;
                (
                    Tone::Bad,
                    format!(
                        "{} of {} tests failed, {at}",
                        count(tests.failed),
                        count(all)
                    ),
                )
            } else {
                (
                    Tone::Good,
                    format!("{} passed, {at}", many(tests.passed, "test", "tests")),
                )
            }
        }
        Checked::Not => (Tone::Look, "No test run found".to_string()),
    }
}

/// The lines that stayed, and what came and went.
fn lines(task: &Task<'_, '_>) -> (String, String) {
    if task.landings.is_empty() {
        let open = task
            .pulls
            .iter()
            .filter(|pull| matches!(pull.is, Became::Open { .. }));
        let waiting: u64 = open.map(|pull| pull.lines.0).sum();
        let line = match waiting {
            0 => "nothing landed".to_string(),
            lines => format!("{} lines not landed", count(lines)),
        };
        return ("—".to_string(), line);
    }
    let brought = task.landings.iter().filter(|landing| !landing.takes_out);
    let (mut into, mut out) = (0, 0);
    let mut is_gone = true;
    for landing in brought {
        into += landing.added;
        out += landing.removed;
        is_gone &= landing.taken_out.is_some();
    }
    let line = if is_gone && into > 0 {
        format!("{} in, all out again", count(into))
    } else {
        format!("{} in, {} out", count(into), count(out))
    };
    (change(task.stayed()), line)
}

fn branches(page: &Page<'_, '_>, replies: &[&Worked<'_>]) -> Vec<Branch> {
    let mut on: BTreeMap<&str, Vec<&Worked<'_>>> = BTreeMap::new();
    for worked in replies {
        let branch = worked.reply.piece.branch.as_deref().unwrap_or("no branch");
        on.entry(branch).or_default().push(worked);
    }
    let mut on: Vec<_> = on.into_iter().collect();
    on.sort_by_key(|(_, replies)| std::cmp::Reverse(newest(replies)));
    let branch = |(name, replies): (&str, Vec<&Worked<'_>>)| {
        let mut by_session: BTreeMap<_, Vec<&Worked<'_>>> = BTreeMap::new();
        for worked in &replies {
            by_session.entry(worked.session).or_default().push(worked);
        }
        let mut sessions: Vec<_> = by_session.into_iter().collect();
        sessions.sort_by_key(|(_, replies)| std::cmp::Reverse(newest(replies)));
        let session = |(name, replies): (&crate::facts::SessionName, Vec<&Worked<'_>>)| {
            one(page, name.to_string(), &replies, Vec::new())
        };
        let sessions = sessions.into_iter().map(session).collect();
        one(page, name.to_string(), &replies, sessions)
    };
    on.into_iter().map(branch).collect()
}

fn newest(replies: &[&Worked<'_>]) -> Option<DateTime<Utc>> {
    replies.iter().map(|worked| worked.at()).max()
}

fn one(
    page: &Page<'_, '_>,
    name: String,
    replies: &[&Worked<'_>],
    sessions: Vec<Branch>,
) -> Branch {
    let sum = Sum::of(replies.iter().copied());
    let on_it = page.work.sessions.iter().filter(|seen| {
        let last = page.work.replies_of(seen).last();
        last.is_some_and(|last| replies.iter().any(|worked| std::ptr::eq(*worked, last)))
    });
    Branch {
        name,
        does: what_it_does(replies, page.work.params),
        state: on_it.map(|seen| seen.state).min(),
        minds: minds(page, replies),
        tokens: {
            let amount = |both| page.work.amount(both);
            let (written, read) = (amount(sum.written_both()), amount(sum.read_both()));
            page.work
                .twice(|size| format!("{} written, {} read", size.of(&written), size.of(&read)))
        },
        thinking: thinking(&sum),
        replies: many(sum.replies, "reply", "replies"),
        sessions,
    }
}
