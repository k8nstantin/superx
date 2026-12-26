//! The eight boxes, each one thing that can need a look, and the headline made
//! of them.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::adapters::Stands;
use crate::board::LAST_DAY;
use crate::facts::Done;
use crate::hub::Became;
use crate::params::{Params, Refusal};
use crate::say::{count, many, percent, time, tokens, when};
use crate::stage::Stage;
use crate::states::State;
use crate::sums::share;
use crate::tasks::{Checked, Task};
use crate::today::{running, Page, Tone};

/// One box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Box {
    /// What it is about.
    pub name: String,
    /// Whether that is right.
    pub tone: Tone,
    /// One number or word.
    pub word: String,
    /// One line.
    pub line: String,
}

fn made(name: &str, tone: Tone, word: impl Into<String>, line: impl Into<String>) -> Box {
    Box {
        name: name.to_string(),
        tone,
        word: word.into(),
        line: line.into(),
    }
}

pub(super) fn boxes(page: &Page<'_, '_>) -> Vec<Box> {
    vec![
        waiting(page),
        nothing_left(page),
        unchecked(page),
        context(page),
        capture(page),
        adapters(page),
        failed(page),
        same_branch(page),
    ]
}

/// "Nothing is broken. 3 things need a look.", and the worst tone.
pub(super) fn headline(boxes: &[Box]) -> (String, Tone) {
    let names = |tone: Tone| -> Vec<&str> {
        let of = boxes.iter().filter(|one| one.tone == tone);
        of.map(|one| one.name.as_str()).collect()
    };
    let (bad, look, not_known) = (names(Tone::Bad), names(Tone::Look), names(Tone::NotKnown));
    let mut said = match bad.as_slice() {
        [] => "Nothing is broken.".to_string(),
        [one] => format!("1 thing is broken: {one}."),
        all => format!("{} things are broken: {}.", all.len(), all.join(", ")),
    };
    said.push_str(&match look.len() {
        0 => " Nothing needs a look.".to_string(),
        1 => " 1 thing needs a look.".to_string(),
        n => format!(" {n} things need a look."),
    });
    if !not_known.is_empty() {
        said.push_str(&format!(" Not known: {}.", not_known.join(", ")));
    }
    let tone = match (bad.is_empty(), look.is_empty(), not_known.is_empty()) {
        (false, ..) => Tone::Bad,
        (true, true, true) => Tone::Good,
        (true, ..) => Tone::Look,
    };
    (said, tone)
}

/// Whether a time is in the last day.
fn is_new(page: &Page<'_, '_>, at: chrono::DateTime<chrono::Utc>) -> bool {
    page.work.now - at <= LAST_DAY
}

fn waiting(page: &Page<'_, '_>) -> Box {
    let is_waiting = |task: &&Task<'_, '_>| task.stage() == Stage::WaitingForYou;
    let pulls = page.tasks.iter().filter(is_waiting);
    let mut pulls: Vec<_> = pulls
        .filter_map(|task| Some((task.standing.open?, task)))
        .collect();
    pulls.sort_by_key(|(opened, _)| *opened);
    let waits = page
        .work
        .sessions
        .iter()
        .filter(|seen| seen.state == State::Paused && (seen.last.turn_ended || seen.last.asks));
    let sessions = crate::len64(waits.count());
    let requests = crate::len64(pulls.len());
    let name = "Waiting for you";
    let since = |(at, task): &(_, &Task<'_, '_>)| {
        format!(
            "{}, open since {}",
            task.product,
            when(*at, page.work.now, page.work.zone)
        )
    };
    let paused = many(sessions, "session", "sessions");
    match (requests, sessions) {
        (0, 0) => made(
            name,
            Tone::Good,
            "Nothing",
            "No pull request and no session waits",
        ),
        (0, _) => made(
            name,
            Tone::Look,
            paused,
            "An agent asked, or its turn is over",
        ),
        (_, 0) => {
            let line = pulls.first().map_or_else(String::new, since);
            made(
                name,
                Tone::Look,
                many(requests, "pull request", "pull requests"),
                line,
            )
        }
        (_, _) => {
            let line = pulls.first().map_or_else(String::new, since);
            let line = format!("{line}; {paused} too");
            made(
                name,
                Tone::Look,
                many(requests, "pull request", "pull requests"),
                line,
            )
        }
    }
}

/// Tasks of the last day whose work is gone, and the tokens written for them.
fn nothing_left(page: &Page<'_, '_>) -> Box {
    let name = "Tokens spent, nothing left";
    let gone = page.tasks.iter().filter(|task| {
        let taken = task.landings.iter().filter(|landing| !landing.takes_out);
        let mut out = taken.filter_map(|landing| landing.taken_out);
        let is_out = matches!(task.stage(), Stage::StartedOver | Stage::TakenOut);
        let is_closed = task.stage() == Stage::Closed;
        let closed = task.pulls.iter().filter_map(|pull| match pull.is {
            Became::Closed { at } => at,
            Became::Open { .. } | Became::Merged { .. } => None,
        });
        (is_out && out.any(|at| is_new(page, at)))
            || (is_closed && closed.max().is_some_and(|at| is_new(page, at)))
    });
    let gone: Vec<(&Task<'_, '_>, u64)> = gone.map(|task| (task, spent(task))).collect();
    let all: u64 = gone.iter().map(|(_, written)| written).sum();
    let why = |task: &Task<'_, '_>| {
        if task.stage() == Stage::Closed {
            "its pull request was closed"
        } else {
            "all lines taken out"
        }
    };
    match gone.as_slice() {
        [] => made(
            name,
            Tone::Good,
            "None",
            "Nothing was taken out in 24 hours",
        ),
        [(task, written)] => {
            let line = format!("{} tokens, {}", tokens(*written), why(task));
            made(name, Tone::Look, task.label(), line)
        }
        more => {
            let line = format!("{} tokens, all of it gone", tokens(all));
            made(name, Tone::Look, format!("{} tasks", more.len()), line)
        }
    }
}

/// Tokens written for the landings of a task that were taken out: those written
/// before the last of them was; all of them when nothing landed.
pub(super) fn spent(task: &Task<'_, '_>) -> u64 {
    let out = task
        .landings
        .iter()
        .filter_map(|landing| landing.taken_out)
        .max();
    let before = task
        .replies
        .iter()
        .filter(|worked| out.is_none_or(|out| worked.at() <= out));
    before.map(|worked| worked.reply.piece.tokens.written).sum()
}

fn unchecked(page: &Page<'_, '_>) -> Box {
    let name = "Unchecked work";
    let landed = |task: &Task<'_, '_>| -> u64 {
        let new = task
            .landings
            .iter()
            .filter(|landing| is_new(page, landing.at));
        new.filter(|landing| !landing.takes_out)
            .map(|landing| landing.added)
            .sum()
    };
    let least = page.work.params.limits.unchecked_lines;
    let mut found: Vec<(u64, &Task<'_, '_>)> = page
        .tasks
        .iter()
        .filter(|task| task.checked(page.work.params) == Checked::Not)
        .map(|task| (landed(task), task))
        .filter(|(lines, _)| *lines >= least.max(1))
        .collect();
    found.sort_by_key(|(lines, _)| std::cmp::Reverse(*lines));
    let lines: u64 = found.iter().map(|(lines, _)| lines).sum();
    let line = format!("{} lines landed, no test run found", count(lines));
    match found.as_slice() {
        [] => made(
            name,
            Tone::Good,
            "None",
            "Every large landing of 24 hours has a check",
        ),
        [(_, task)] => made(name, Tone::Look, task.label(), line),
        more => made(name, Tone::Look, format!("{} tasks", more.len()), line),
    }
}

fn context(page: &Page<'_, '_>) -> Box {
    let running = page
        .work
        .sessions
        .iter()
        .filter(|seen| seen.state == State::Running);
    let shares = running.filter_map(|seen| {
        let (share, said) = running::context(page, seen)?;
        Some((share?, said))
    });
    let fullest = shares.max_by(|(a, _), (b, _)| a.total_cmp(b));
    let Some((share, said)) = fullest else {
        return made("Context", Tone::Good, "Clear", "No session runs");
    };
    let line = format!("Fullest session {said}");
    if share * 100.0 >= page.work.params.limits.context_pct {
        made("Context", Tone::Look, "Filling up", line)
    } else {
        made("Context", Tone::Good, "Clear", line)
    }
}

/// How each adapter that is asked stands, by its name; none when it did not say
/// or no longer says.
fn stands<'p>(page: &'p Page<'_, '_>) -> Vec<(&'p str, Option<&'p Stands>)> {
    let adapters = page.work.params.adapters.iter().map(|adapter| {
        let known = page.work.outside.adapters.get(&adapter.agent);
        let known = known.filter(|known| known.failing.is_none());
        (adapter.name.as_str(), known.and_then(|known| known.last()))
    });
    adapters.collect()
}

fn capture(page: &Page<'_, '_>) -> Box {
    let name = "Capture";
    let clock = page.work;
    if let Some((since, _)) = &page.going.failing {
        let since = when(*since, clock.now, clock.zone);
        let line = format!("The database gives no answer since {since}: these numbers are old");
        return made(name, Tone::Bad, "Not known", line);
    }
    let stands = stands(page);
    let behind = stands.iter().filter_map(|(adapter, stands)| match stands {
        Some(Stands::Behind { bytes, since, .. }) => Some((adapter, *bytes, *since)),
        Some(Stands::UpToDate | Stands::Stopped) | None => None,
    });
    if let Some((adapter, bytes, since)) = behind.min_by_key(|(_, _, since)| *since) {
        let since = when(since, clock.now, clock.zone);
        let line = format!("{adapter}: {} bytes wait, since {since}", count(bytes));
        return made(name, Tone::Bad, "Behind", line);
    }
    let last = page.work.sessions.iter().map(|seen| seen.last.at).max();
    let line = last.map_or_else(
        || "No line in the window".to_string(),
        |at| format!("Last line {} ago", time(clock.now - at)),
    );
    if stands.iter().any(|(_, stands)| stands.is_none()) {
        return made(name, Tone::NotKnown, "Not known", line);
    }
    let stopped = stands
        .iter()
        .filter(|(_, stands)| *stands == Some(&Stands::Stopped));
    match stopped.count() {
        0 => made(name, Tone::Good, "Up to date", line),
        _ => made(name, Tone::Bad, "Stopped", line),
    }
}

fn adapters(page: &Page<'_, '_>) -> Box {
    let stands = stands(page);
    let of = |is: fn(Option<&Stands>) -> bool| -> Vec<&str> {
        let names = stands.iter().filter(|(_, stands)| is(*stands));
        names.map(|(name, _)| *name).collect()
    };
    let stopped = of(|stands| stands == Some(&Stands::Stopped));
    let not_known = of(|stands| stands.is_none());
    let run = stands.len() - stopped.len() - not_known.len();
    let word = format!("{run} of {} running", stands.len());
    if !stopped.is_empty() {
        let line = format!("{} does not run", stopped.join(", "));
        return made("Adapters", Tone::Bad, word, line);
    }
    if !not_known.is_empty() {
        let line = format!("{} gives no answer", not_known.join(", "));
        return made("Adapters", Tone::NotKnown, word, line);
    }
    let names: Vec<&str> = stands.iter().map(|(name, _)| *name).collect();
    made("Adapters", Tone::Good, word, names.join(", "))
}

/// Who refused a call; none for one that failed.
pub(super) fn refused_by<'p>(done: &Done, params: &'p Params) -> Option<&'p str> {
    let error = done.error.as_deref()?;
    let is_one = |refusal: &&Refusal| {
        error.starts_with(&refusal.begins)
            && refusal
                .holds
                .as_ref()
                .is_none_or(|holds| error.contains(holds))
    };
    let refusal = params.refusals.iter().find(is_one);
    refusal.map(|refusal| refusal.by.as_str())
}

/// Calls with a result: all, those that failed, and those that were refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Results {
    pub all: u64,
    pub failed: u64,
    pub refused: u64,
}

impl Results {
    pub(super) fn of<'d>(done: impl Iterator<Item = &'d Done>, params: &Params) -> Self {
        let mut results = Self::default();
        for done in done {
            results.all += 1;
            match (&done.error, refused_by(done, params)) {
                (None, _) => {}
                (Some(_), Some(_)) => results.refused += 1,
                (Some(_), None) => results.failed += 1,
            }
        }
        results
    }

    /// The share that failed, of those that were not refused.
    pub(super) fn failed_share(self) -> Option<f64> {
        share(
            self.failed as f64,
            self.all.saturating_sub(self.refused) as f64,
        )
    }
}

fn failed(page: &Page<'_, '_>) -> Box {
    let name = "Commands that failed";
    let calls = page.work.replies.iter().flat_map(|worked| &worked.calls);
    let new = calls
        .filter_map(|called| called.done)
        .filter(|done| is_new(page, done.at));
    let results = Results::of(new, page.work.params);
    let Some(share) = results.failed_share() else {
        return made(name, Tone::Good, "None", "No command in 24 hours");
    };
    let ran = count(results.all.saturating_sub(results.refused));
    let mut line = format!("{} of {ran}", count(results.failed));
    if results.refused > 0 {
        line.push_str(&format!("; {} more were refused", count(results.refused)));
    }
    let is_much = share * 100.0 >= page.work.params.limits.failed_pct;
    made(
        name,
        if is_much { Tone::Look } else { Tone::Good },
        percent(share),
        line,
    )
}

fn same_branch(page: &Page<'_, '_>) -> Box {
    let name = "Agents on the same branch";
    let mut on: BTreeMap<(String, String), u64> = BTreeMap::new();
    for seen in page
        .work
        .sessions
        .iter()
        .filter(|seen| seen.state != State::Ended)
    {
        let Some(last) = page.work.last_own(seen) else {
            continue;
        };
        let branch = last.reply.piece.branch.as_deref();
        if let (Some(product), Some(branch)) = (last.place.product.as_deref(), branch) {
            *on.entry((product.to_string(), branch.to_string()))
                .or_default() += 1;
        }
    }
    let shared: Vec<_> = on.iter().filter(|(_, sessions)| **sessions > 1).collect();
    match shared.first() {
        None => made(name, Tone::Good, "None", "One agent to a branch"),
        Some(((product, branch), sessions)) => {
            let word = many(crate::len64(shared.len()), "branch", "branches");
            made(
                name,
                Tone::Look,
                word,
                format!("{product} {branch}: {sessions} sessions"),
            )
        }
    }
}
