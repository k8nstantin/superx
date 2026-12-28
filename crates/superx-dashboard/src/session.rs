//! The head of a session's pages: what it is of, who works in it, and the
//! strip of its replies.

use serde::Serialize;
use ts_rs::TS;

use crate::facts::SessionName;
use crate::front::{adapters, capture, running, Light};
use crate::ground::grounds;
use crate::held::Held;
use crate::labels;
use crate::say::{self, Amount, Clock};
use crate::states::State;
use crate::talk::{begins, goes_on};
use crate::tasks::tasks;
use crate::today::{one_size, OneSize};
use crate::work::{Place, Seen, Work, Worked};

/// What a session's pages say above everything else.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct SessionHead {
    /// The time on the wall it is of.
    pub as_of: String,
    /// How often the page asks again, in seconds.
    pub page_secs: u32,
    /// The most it waits before it asks again after failures, in seconds.
    pub retry_max_secs: u32,
    /// How many lines the export's choice of the first ones keeps.
    pub tool_lines: usize,
    /// Whose token the one size is.
    pub one_size: OneSize,
    /// Whether everything is captured.
    pub capture: Light,
    /// How many adapters run.
    pub adapters: Light,
    /// How many sessions run.
    pub running: usize,
    /// Its name, `AGENT/KEY`.
    pub session: String,
    /// The beginning of its key.
    pub short: String,
    /// Its product.
    pub product: String,
    /// Its task; none on the main line or without a branch.
    pub key: Option<String>,
    /// What the task is about, when that is known.
    pub title: Option<String>,
    /// Whether it runs.
    pub state: State,
    /// How long ago its last line was: `3 min ago`.
    pub ago: String,
    /// Whether it can still get lines.
    pub goes_on: bool,
    /// Its model; none before its first reply.
    pub model: Option<String>,
    /// The model's colour.
    pub colour: String,
    /// The effort asked of it.
    pub effort: Option<String>,
    /// Said when the session began before what is held.
    pub begins: Option<String>,
    /// Its replies; none before the first.
    pub strip: Option<Strip>,
}

/// What the operator wrote, and the context, reply by reply.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Strip {
    /// A bar for each reply, in their order.
    pub bars: Vec<Bar>,
    /// Where the operator wrote.
    pub turns: Vec<Wrote>,
    /// The highest bar.
    pub top: Amount,
    /// When the first reply began: `26 Dec, 08:12`.
    pub from: String,
    /// When the last one did: `14:02`.
    pub to: String,
}

/// One reply, or neighbours that share a place.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, rename = "StripBar", export_to = "../ui/src/generated/")]
pub struct Bar {
    /// When it began, in milliseconds since 1970.
    #[ts(type = "number")]
    pub at: i64,
    /// The context the model read, in tokens; of neighbours, the most.
    pub context: f64,
    /// The model's colour.
    pub colour: String,
    /// When, how many and how much, in words.
    pub said: String,
}

/// A turn of the operator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "StripTurn", export_to = "../ui/src/generated/")]
pub struct Wrote {
    /// The bar it stands over.
    pub bar: usize,
    /// When.
    pub time: String,
}

/// The head of `session`, as it stands; none when it is not held. From what is
/// held, without a call. Computation, for a thread that may be kept busy.
#[must_use]
pub fn head(held: &Held, clock: Clock, session: &SessionName) -> Option<SessionHead> {
    let resolved = held.params();
    let going = held.going();
    let facts = held.facts();
    let outside = held.outside();
    let moment = (clock.now, clock.zone);
    let work = Work::at(moment, &facts, &outside, &resolved.params);
    let seen = work.sessions.iter().find(|seen| seen.name == session)?;
    let grounds = grounds(&work);
    let tasks = tasks(&work, &grounds);
    let last = work.last_own(seen);
    let place = last.map_or_else(Place::default, |last| last.place.clone());
    let mind = last.map(|last| labels::mind(&work, &last.mind));
    let title = labels::task_at(&tasks, &place).and_then(|task| task.title.clone());
    let secs = |time: std::time::Duration| u32::try_from(time.as_secs()).unwrap_or(u32::MAX);
    Some(SessionHead {
        as_of: clock.zone.wall(clock.now).format("%H:%M").to_string(),
        page_secs: secs(resolved.params.page),
        retry_max_secs: secs(resolved.params.paces.passes.most),
        tool_lines: resolved.params.talk.tool_lines,
        one_size: one_size(&work),
        capture: capture(&work, &going),
        adapters: adapters(&work),
        running: running(&work),
        session: session.to_string(),
        short: crate::front::now::short(&session.key),
        product: labels::product(&place),
        key: place.task.as_ref().map(ToString::to_string),
        title,
        state: seen.state,
        ago: format!("{} ago", say::time(work.now - seen.last.at)),
        goes_on: goes_on(seen.state),
        colour: mind
            .as_ref()
            .map_or_else(|| labels::NO_ROW.to_string(), |mind| mind.colour.clone()),
        model: mind.as_ref().map(|mind| mind.model.clone()),
        effort: mind.and_then(|mind| mind.effort),
        begins: begins(&work, session),
        strip: strip(&work, seen, resolved.params.talk.strip_bars),
    })
}

/// The strip of the session's own agent, in at most `most` bars; none without
/// a reply.
fn strip(work: &Work<'_>, seen: &Seen<'_>, most: usize) -> Option<Strip> {
    let replies = work.replies_of(seen).iter();
    let own: Vec<&Worked<'_>> = replies
        .filter(|worked| worked.reply.piece.helper.is_none())
        .collect();
    let (first, last) = (own.first()?, own.last()?);
    let each = own.len().div_ceil(most.max(1));
    let bars: Vec<Bar> = own
        .chunks(each)
        .filter_map(|some| bar(work, some))
        .collect();
    let time = |at, form: &str| work.zone.wall(at).format(form).to_string();
    let turns = seen.facts.turns.iter().filter(|(at, _)| *at >= work.from);
    let turns = turns.map(|(at, _)| Wrote {
        // Over the first reply after it; the last one's when none is yet.
        bar: (own.partition_point(|worked| worked.at() < *at) / each)
            .min(bars.len().saturating_sub(1)),
        time: time(*at, "%H:%M"),
    });
    let contexts = own.iter().map(|worked| worked.reply.piece.tokens.read());
    Some(Strip {
        turns: turns.collect(),
        bars,
        top: Amount::tokens(contexts.max().unwrap_or(0)),
        from: time(first.at(), "%-d %b, %H:%M"),
        to: time(last.at(), "%H:%M"),
    })
}

/// The bar of replies that share a place.
fn bar(work: &Work<'_>, some: &[&Worked<'_>]) -> Option<Bar> {
    let read = |worked: &&&Worked<'_>| worked.reply.piece.tokens.read();
    let first = some.first()?;
    let most = some.iter().max_by_key(read)?;
    let mind = labels::mind(work, &most.mind);
    let time = work.zone.wall(first.at()).format("%-d %b, %H:%M");
    let context = say::tokens(read(&most));
    let said = match some.len() {
        1 => format!("{time}: {}, context {context}", mind.whole()),
        n => format!(
            "{n} replies from {time} on: {}, context up to {context}",
            mind.whole()
        ),
    };
    Some(Bar {
        at: first.at().timestamp_millis(),
        context: read(&most) as f64,
        colour: mind.colour,
        said,
    })
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
