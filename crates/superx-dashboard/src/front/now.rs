//! The table Running now: a row for each session that runs, then each that is
//! paused, and under it those that ended in the last day.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::Session;
use crate::labels;
use crate::range::messages;
use crate::say::{self, percent, Amount};
use crate::states::State;
use crate::sums::Sum;
use crate::tasks::Task;
use crate::today::boxes::Results;
use crate::today::running::{context, ended, hover, thinking, Ended};
use crate::work::{Place, Seen, Work, Worked};

use super::changed::{shipped, Changed};
use super::doing::{doing, Doing};

/// How much of a session's key tells it from the others.
const SHORT: usize = 8; // skill-allow: §9-const — the width the locked design gives it

/// The section Running now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Now {
    /// Those that run, the busiest first, then those that are paused.
    pub rows: Vec<NowRow>,
    /// Those that ended in the last day.
    pub ended: Vec<Ended>,
    /// The address of all of them.
    pub all: String,
}

/// One session.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct NowRow {
    /// Its name, `AGENT/KEY`.
    pub session: String,
    /// Whether it runs.
    pub state: State,
    /// Its product.
    pub product: String,
    /// Its task; none on the main line or without a branch.
    pub key: Option<String>,
    /// Its branch, when it has one, and the beginning of its key.
    pub under: String,
    /// What it does, its task and its branch.
    pub hover: String,
    /// The address of its conversation.
    pub opens: String,
    /// Its model.
    pub model: String,
    /// Its model's colour.
    pub colour: String,
    /// The effort asked of it.
    pub effort: Option<String>,
    /// What it does now.
    pub doing: Doing,
    /// Its context, as a share of 1 of what the model takes.
    pub context: Option<f64>,
    /// Its context in words.
    pub context_said: String,
    /// The files under its hands, the newest first.
    pub files: Vec<File>,
    /// Whether it waits for the operator.
    pub waits: bool,
    /// The newest thing it shipped, and how long ago.
    pub shipped: Option<Shipped>,
    /// The share of what it wrote again that nobody asked for, and how many
    /// files it came back to.
    pub circling: String,
    /// The same in words.
    pub circling_said: String,
    /// How many messages it has.
    pub messages: String,
    /// Lines put in.
    pub added: u64,
    /// Lines taken out.
    pub removed: u64,
    /// Tokens written.
    pub written: Amount,
    /// The share of thinking.
    pub thinking: String,
    /// The same as a share of 1; none when it is not captured.
    pub thinking_at: Option<f64>,
    /// Working time.
    pub time: Amount,
    /// How many of its calls failed.
    pub fails: u64,
    /// How long since its last line.
    pub idle: String,
}

/// A file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct File {
    /// Its name.
    pub name: String,
    /// Where it is.
    pub path: String,
}

/// Something shipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Shipped {
    /// What.
    pub what: String,
    /// How long ago.
    pub ago: String,
}

/// The table, its numbers from `from` on.
#[must_use]
pub fn now(work: &Work<'_>, tasks: &[Task<'_, '_>], from: DateTime<Utc>) -> Now {
    let open = work.sessions.iter().filter(|s| s.state != State::Ended);
    let mut rows: Vec<(u64, NowRow)> = open.map(|seen| row(work, tasks, seen, from)).collect();
    rows.sort_by(|(more, a), (less, b)| {
        let by_state = a.state.cmp(&b.state);
        by_state
            .then(less.cmp(more))
            .then_with(|| a.session.cmp(&b.session))
    });
    Now {
        rows: rows.into_iter().map(|(_, row)| row).collect(),
        ended: ended(work),
        all: work.params.sessions_at.clone(),
    }
}

/// How many messages a session has, and its row.
fn row(
    work: &Work<'_>,
    tasks: &[Task<'_, '_>],
    seen: &Seen<'_>,
    from: DateTime<Utc>,
) -> (u64, NowRow) {
    let all = work.replies_of(seen).iter();
    let replies: Vec<&Worked<'_>> = all.filter(|worked| worked.at() >= from).collect();
    let last = work.last_own(seen);
    let place = last.map_or_else(Place::default, |last| last.place.clone());
    let branch = last.and_then(|last| last.reply.piece.branch.as_deref());
    let mind = last.map(|last| labels::mind(work, &last.mind));
    let (context, context_said) = context(work, seen).unwrap_or((None, NOTHING.to_string()));
    let sum = Sum::of(replies.iter().copied());
    let changed = Changed::of(work, seen.facts, &replies);
    let (circling, circling_said) = circling(work, &changed);
    let results = replies.iter().flat_map(|worked| &worked.calls);
    let results = Results::of(results.filter_map(|called| called.done), work.params);
    let messages = messages(seen.facts, &replies, from);
    let is_running = seen.state == State::Running;
    let shipped = shipped(work, &replies);
    let row = NowRow {
        session: seen.name.to_string(),
        state: seen.state,
        product: labels::product(&place),
        key: place.task.as_ref().map(ToString::to_string),
        under: under(branch, &seen.name.key),
        hover: hover(work, tasks, seen),
        opens: opens(work, seen.facts),
        model: mind
            .as_ref()
            .map_or_else(|| "No reply yet".to_string(), |mind| mind.model.clone()),
        colour: mind
            .as_ref()
            .map_or_else(|| labels::NO_ROW.to_string(), |mind| mind.colour.clone()),
        effort: mind.and_then(|mind| mind.effort),
        doing: if is_running {
            doing(work, &replies)
        } else {
            Doing::Quiet
        },
        context,
        context_said,
        files: changed.files.iter().map(|path| file(path)).collect(),
        waits: !is_running && (seen.last.turn_ended || seen.last.asks),
        shipped: shipped.map(|(what, ago)| Shipped {
            what,
            ago: brief(ago),
        }),
        circling,
        circling_said,
        messages: messages.to_string(),
        added: changed.added,
        removed: changed.replaced,
        written: work.amount(sum.written_both()),
        thinking: thinking(&sum),
        thinking_at: sum.thinking_share(),
        time: Amount::time(sum.working_time()),
        fails: results.failed,
        idle: brief(work.now - seen.last.at),
    };
    (messages, row)
}

/// Stands where there is nothing to say.
const NOTHING: &str = "—";

/// The beginning of a session's key.
pub(crate) fn short(key: &str) -> String {
    key.chars().take(SHORT).collect()
}

/// `7-tail · 0a1b2c3d`.
fn under(branch: Option<&str>, key: &str) -> String {
    let short = short(key);
    branch.map_or_else(|| short.clone(), |branch| format!("{branch} · {short}"))
}

/// Where a session opens: until its own page is built, in the dashboard that
/// has one, by the id of its entity.
pub(crate) fn opens(work: &Work<'_>, session: &Session) -> String {
    let all = &work.params.sessions_at;
    let one = |entity| format!("{all}&session={entity}");
    session.entity.map_or_else(|| all.clone(), one)
}

fn file(path: &str) -> File {
    File {
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        path: path.to_string(),
    }
}

/// `21% · 4`, `4`, or a dash; and what that says.
fn circling(work: &Work<'_>, changed: &Changed<'_>) -> (String, String) {
    let times = work.params.spans.revisit_at;
    let back = changed.came_back_to(times);
    // A share that rounds to nothing is none.
    let own = changed.own_share().filter(|share| *share >= 0.005);
    let files = say::many(back, "file", "files");
    let back_said = format!("{files} written {times} times or more");
    match own {
        Some(share) => {
            let said = percent(share);
            let line = format!("{said} of what it wrote again nobody asked for; {back_said}");
            (format!("{said} · {back}"), line)
        }
        None if back > 0 => (back.to_string(), back_said),
        None => (NOTHING.to_string(), back_said),
    }
}

/// `25 m`: a time where there is little room.
fn brief(span: TimeDelta) -> String {
    say::time(span).replace(" min", " m")
}
