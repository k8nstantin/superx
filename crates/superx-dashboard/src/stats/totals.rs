//! What the whole range comes to: the numbers of the gauges and of every box
//! that has one number.

use std::collections::BTreeSet;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::did::Ship;
use crate::marks::Mark;
use crate::say::Amount;
use crate::sums::{share, Both};
use crate::time::middle;
use crate::work::Work;

use super::group::{Group, Tally};
use super::landed::Landed;
use super::steps::Span;
use super::{each, Num};

/// What was sent off by a command that did not fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct SentOff {
    /// Commits made.
    pub commits: Num,
    /// Pushes.
    pub pushes: Num,
    /// Pull requests opened.
    pub opened: Num,
    /// Pull requests merged.
    pub merged: Num,
}

impl SentOff {
    fn of(span: &Span<'_, '_>) -> Self {
        let shipped: Vec<Ship> = span.steps.iter().flat_map(|step| step.shipped()).collect();
        let n = |is: fn(&Ship) -> bool| Num(crate::len64(shipped.iter().filter(|s| is(s)).count()));
        Self {
            commits: n(|ship| matches!(ship, Ship::Commit)),
            pushes: n(|ship| matches!(ship, Ship::Push)),
            opened: n(|ship| matches!(ship, Ship::Opened)),
            merged: n(|ship| matches!(ship, Ship::Merged(_))),
        }
    }
}

/// The numbers of the range.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Totals {
    /// What every table counts for a group, for all of it.
    pub all: Group,
    /// Its calls.
    pub calls: Num,
    /// Those that ran and ended.
    pub ended: Num,
    /// Those that failed, of them.
    pub fail_share: Option<f64>,
    /// Those that were refused.
    pub denials: Num,
    /// Writes that do not say how many lines they took out.
    pub unsaid: Num,
    /// Lines written again because the operator asked.
    pub asked_lines: Num,
    /// Those nobody asked for.
    pub own_lines: Num,
    /// Calls that changed something.
    pub edits: Num,
    /// Files changed as often as the parameter says, or more.
    pub thrashed: Num,
    /// Errors of compilers.
    pub compile_errors: Num,
    /// Calls that built.
    pub builds: Num,
    /// Commands of git and gh.
    pub git: Num,
    /// Calls of helper agents.
    pub helpers: Num,
    /// Calls of MCP tools.
    pub mcp: Num,
    /// Calls of the web.
    pub web: Num,
    /// What was sent off.
    pub shipped: SentOff,
    /// Lines that landed.
    pub landed: Num,
    /// Tokens written for a line that landed.
    pub a_landed_line: Option<Amount>,
    /// Tokens written for a pull request merged.
    pub a_merge: Option<Amount>,
    /// Tokens of thinking.
    pub thinking: Amount,
    /// Tokens read from the store.
    pub cached: Amount,
    /// All tokens read.
    pub read: Amount,
    /// What was read from the store, of all that was read.
    pub cache_share: Option<f64>,
    /// Tokens written while the operator had written nothing for a while.
    pub away: Amount,
    /// Hours with a message.
    pub active_hours: Num,
    /// The hours of the range.
    pub hours: Num,
    /// The longest time without a message, in seconds.
    pub quiet_secs: f64,
    /// The most sessions that wrote inside one stretch of five minutes.
    pub at_once: Num,
    /// Times the operator broke in.
    pub stepped_in: Num,
    /// Commands ended before their time.
    pub interrupted: Num,
    /// Contexts emptied.
    pub emptied: Num,
    /// The operator's turns.
    pub turns: Num,
    /// Between two turns of one session, the middle one, in seconds.
    pub alone_secs: Option<f64>,
}

/// What `span` comes to; `landed` is what landed in it.
#[must_use]
pub fn totals(span: &Span<'_, '_>, landed: &[Landed]) -> Totals {
    let work = span.work;
    let all = Tally::all(span);
    let written = all.sum.written_both();
    let tools = &work.params.tools;
    let calls = |is: &dyn Fn(&str) -> bool| {
        let such = span.steps.iter().filter(|step| is(&step.called.asked.tool));
        Num(crate::len64(such.count()))
    };
    let labels = span.steps.iter().flat_map(|step| step.labels());
    let git = labels.filter(|label| label.starts_with("git ") || label.starts_with("gh "));
    let often = work.params.spans.revisit_at;
    let thrashed = all.files.values().filter(|(times, _)| *times >= often);
    let shipped = SentOff::of(span);
    let lines: u64 = landed.iter().map(|landed| landed.added.0).sum();
    let cached = cached(span);
    let read = all.sum.read_both();
    let times = Times::of(span);
    let marks = |is: fn(&Mark) -> bool| marked(span, is);
    Totals {
        calls: Num(crate::len64(span.steps.len())),
        ended: Num(all.ended()),
        fail_share: share(all.failed as f64, all.ended() as f64),
        denials: Num(all.refused),
        unsaid: Num(all.unsaid),
        asked_lines: Num(all.asked_lines),
        own_lines: Num(all.own_lines),
        edits: Num(all.asked_edits + all.own_edits),
        thrashed: Num(crate::len64(thrashed.count())),
        compile_errors: Num(all.compile_errors),
        builds: Num(all.builds),
        git: Num(crate::len64(git.count())),
        helpers: calls(&|tool| tools.is_helper(tool)),
        mcp: calls(&|tool| tool.starts_with("mcp__")),
        web: calls(&|tool| tools.is_web(tool)),
        landed: Num(lines),
        a_landed_line: each(work, written, lines),
        a_merge: each(work, written, shipped.merged.0),
        shipped,
        thinking: work.amount(all.sum.thinking_both()),
        cached: work.amount(cached),
        read: work.amount(read),
        cache_share: share(cached.n as f64, read.n as f64),
        away: work.amount(away(span)),
        active_hours: Num(times.active_hours),
        hours: Num(times.hours),
        quiet_secs: times.quiet.as_seconds_f64(),
        at_once: Num(times.at_once),
        stepped_in: marks(|mark| *mark == Mark::SteppedIn),
        interrupted: marks(|mark| *mark == Mark::Interrupted),
        emptied: marks(|mark| matches!(mark, Mark::Emptied(_))),
        turns: Num(span.turns()),
        alone_secs: middle(between_turns(work, span.from)),
        all: Group::of(work, (String::new(), None), &all, written.n),
    }
}

/// How many marks of a kind the sessions have in the range.
fn marked(span: &Span<'_, '_>, is: fn(&Mark) -> bool) -> Num {
    let sessions = span.work.sessions.iter();
    let counts = sessions.map(|seen| seen.facts.marks.count(span.from, is));
    Num(counts.sum())
}

fn cached(span: &Span<'_, '_>) -> Both {
    let mut cached = Both::default();
    for (_, worked) in &span.replies {
        cached.add(worked.reply.piece.tokens.cached, worked.scale);
    }
    cached
}

/// What was written while the operator had written nothing for a while.
fn away(span: &Span<'_, '_>) -> Both {
    let within = span.work.params.spans.steering_secs;
    let mut away = Both::default();
    for (seen, worked) in &span.replies {
        if !seen.facts.is_steered(worked.at(), within) {
            away.add(worked.reply.piece.tokens.written, worked.scale);
        }
    }
    away
}

/// The time between each two turns of a session, in seconds.
fn between_turns(work: &Work<'_>, from: DateTime<Utc>) -> Vec<f64> {
    let of = |turns: Vec<DateTime<Utc>>| -> Vec<f64> {
        let pairs = turns.iter().zip(turns.iter().skip(1));
        pairs
            .map(|(one, next)| (*next - *one).as_seconds_f64())
            .collect()
    };
    let turns = work.sessions.iter().map(|seen| {
        let all = seen.facts.turns.iter().map(|(at, _)| *at);
        all.filter(|at| *at >= from).collect()
    });
    turns.flat_map(of).collect()
}

/// When there was something in the range.
struct Times {
    active_hours: u64,
    hours: u64,
    quiet: TimeDelta,
    at_once: u64,
}

impl Times {
    fn of(span: &Span<'_, '_>) -> Self {
        let mut times: Vec<_> = span
            .messages()
            .map(|(at, seen, _)| (at, seen.name))
            .collect();
        times.sort_unstable();
        let part =
            |at: &DateTime<Utc>, long: TimeDelta| at.timestamp().div_euclid(long.num_seconds());
        let hour = TimeDelta::hours(1);
        let at_once = TimeDelta::seconds(span.work.params.spans.at_once_secs.into());
        let hours: BTreeSet<i64> = times.iter().map(|(at, _)| part(at, hour)).collect();
        let sessions: BTreeSet<_> = times
            .iter()
            .map(|(at, name)| (part(at, at_once), *name))
            .collect();
        let sessions: Vec<_> = sessions.into_iter().collect();
        let at_once = sessions
            .chunk_by(|(a, _), (b, _)| a == b)
            .map(<[_]>::len)
            .max();
        let now = span.work.now;
        let starts = std::iter::once(span.from).chain(times.iter().map(|(at, _)| *at));
        let ends = times.iter().map(|(at, _)| *at).chain(std::iter::once(now));
        let quiet = starts.zip(ends).map(|(start, end)| end - start).max();
        let long = (now - span.from).num_seconds().max(1);
        Self {
            active_hours: crate::len64(hours.len()),
            hours: u64::try_from(long)
                .unwrap_or(1)
                .div_ceil(TimeDelta::hours(1).num_seconds().unsigned_abs()),
            quiet: quiet.unwrap_or(now - span.from),
            at_once: at_once.map_or(0, crate::len64),
        }
    }
}
