//! The facts of one moment, each reply with what is not in its own lines: its
//! model, its product and task, the time it took, and what its tokens are in
//! one size.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use chrono::{DateTime, TimeDelta, Utc};

use crate::board::month;
use crate::facts::{Asked, Done, Facts, Piece, Reply, Session, SessionName, Text};
use crate::models::Model;
use crate::outside::Outside;
use crate::params::Params;
use crate::product::task_of;
use crate::say::{Amount, Size, Twice};
use crate::size::{Scale, Sizes};
use crate::states::{state, Last, State};
use crate::sums::Both;
use crate::time::Zone;

/// A model's answer that took longer, while it wrote next to nothing, was this
/// Mac asleep.
const ASLEEP_AFTER: TimeDelta = TimeDelta::seconds(600);
/// Next to nothing: fewer tokens a second.
const ASLEEP_UNDER: f64 = 5.0; // skill-allow: §9-const — with the one above, what a sleeping Mac looks like, by the spec
/// A line of Antigravity that names no folder is of the product of the nearest
/// line that does, within this.
const NEAR: TimeDelta = TimeDelta::hours(1);

/// A model and the effort asked of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mind {
    /// The model's own id; none when no line says it.
    pub model: Option<Text>,
    /// The effort.
    pub effort: Option<Text>,
}

/// What a piece of work belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    /// The product; none when its folder is in none.
    pub product: Option<Text>,
    /// The task; none for the main line, or without a branch.
    pub task: Option<Text>,
}

/// A call, and its result when there is one.
#[derive(Debug, Clone, Copy)]
pub struct Called<'a> {
    /// The call.
    pub asked: &'a Asked,
    /// Its result.
    pub done: Option<&'a Done>,
}

/// One reply and all that is known of it.
#[derive(Debug, Clone)]
pub struct Worked<'a> {
    /// Its session.
    pub session: &'a SessionName,
    /// The reply.
    pub reply: &'a Reply,
    /// Who wrote it.
    pub mind: Mind,
    /// What it is of.
    pub place: Place,
    /// What its tokens are against the one size.
    pub scale: Scale,
    /// How long the model took.
    pub model_time: TimeDelta,
    /// How long its calls ran.
    pub command_time: TimeDelta,
    /// Whether the model's time was this Mac asleep, and is left out.
    pub slept: bool,
    /// Its calls, in their order.
    pub calls: Vec<Called<'a>>,
}

impl Worked<'_> {
    /// When it began.
    #[must_use]
    pub fn at(&self) -> DateTime<Utc> {
        self.reply.piece.at
    }

    /// Model time and command time.
    #[must_use]
    pub fn working_time(&self) -> TimeDelta {
        self.model_time + self.command_time
    }
}

/// A turn of the operator, with what answered it.
#[derive(Debug, Clone)]
pub struct Turned<'a> {
    /// When.
    pub at: DateTime<Utc>,
    /// As written.
    pub text: &'a Text,
    /// Its session.
    pub session: &'a SessionName,
    /// The model that answered first; none when none did.
    pub mind: Option<Mind>,
    /// What the first answer was of.
    pub place: Place,
}

/// A session at the moment.
#[derive(Debug, Clone)]
pub struct Seen<'a> {
    /// Its name.
    pub name: &'a SessionName,
    /// Its facts.
    pub facts: &'a Session,
    /// Whether it runs.
    pub state: State,
    /// What its last lines say.
    pub last: Last,
    /// The place of its replies in [`Work::replies`].
    replies: std::ops::Range<usize>,
}

/// Every reply, turn and session of one moment: those of its window. What is
/// older is held until it is forgotten, and is no part of it.
pub struct Work<'a> {
    /// The moment.
    pub now: DateTime<Utc>,
    /// The first moment of the window.
    pub from: DateTime<Utc>,
    /// The clock on the wall.
    pub zone: Zone,
    /// The parameters in force.
    pub params: &'a Params,
    /// What the other sources said.
    pub outside: &'a Outside,
    /// Every reply, by session, and in it in the order they began.
    pub replies: Vec<Worked<'a>>,
    /// Every turn, in the order of time.
    pub turns: Vec<Turned<'a>>,
    /// Every session.
    pub sessions: Vec<Seen<'a>>,
    /// The size of each model's token, and the one size.
    pub sizes: Sizes,
}

impl<'a> Work<'a> {
    /// The facts as they stand at `now`.
    #[must_use]
    pub fn at(
        (now, zone): (DateTime<Utc>, Zone),
        facts: &'a Facts,
        outside: &'a Outside,
        params: &'a Params,
    ) -> Self {
        let mut work = Self {
            now,
            from: facts.from(zone, now, params.days),
            zone,
            params,
            outside,
            replies: Vec::new(),
            turns: Vec::new(),
            sessions: Vec::new(),
            sizes: Sizes::default(),
        };
        let mains = mains(outside, params);
        for (name, session) in facts.sessions() {
            let Some(last) = session.last.filter(|last| *last >= work.from) else {
                continue;
            };
            let from = work.replies.len();
            work.replies.extend(replies(name, session, &work, &mains));
            let own = work.replies.get(from..).unwrap_or(&[]);
            work.turns.extend(turns((name, session), own, work.from));
            let last = last_of(last, session, own, &params.asking);
            let state = state(last, now, params.quiet);
            work.sessions.push(Seen {
                name,
                facts: session,
                state,
                last,
                replies: from..work.replies.len(),
            });
        }
        work.turns.sort_by_key(|turn| turn.at);
        work.sizes = Sizes::of(&work.replies, &params.size, month(zone, now));
        for worked in &mut work.replies {
            worked.scale = work.sizes.scale(&worked.mind.model);
        }
        work
    }

    /// How many days back the window begins.
    #[must_use]
    pub fn days(&self) -> i64 {
        (self.zone.day(self.now) - self.zone.day(self.from)).num_days()
    }

    /// The replies of a session, in the order they began.
    #[must_use]
    pub fn replies_of(&self, session: &Seen<'_>) -> &[Worked<'a>] {
        self.replies.get(session.replies.clone()).unwrap_or(&[])
    }

    /// The calls of a session that may still run.
    #[must_use]
    pub fn open_calls(&self, session: &Seen<'_>) -> Vec<Called<'a>> {
        open_calls(session.facts, self.replies_of(session))
    }

    /// The last reply of a session's own agent.
    #[must_use]
    pub fn last_own(&self, session: &Seen<'_>) -> Option<&Worked<'a>> {
        last_own(self.replies_of(session))
    }

    /// The replies that began at `from` or after.
    pub fn since(&self, from: DateTime<Utc>) -> impl Iterator<Item = &Worked<'a>> {
        self.replies
            .iter()
            .filter(move |worked| worked.at() >= from)
    }

    /// The row of a model in the table.
    #[must_use]
    pub fn model(&self, id: Option<&str>) -> Option<&'a Model> {
        row(self.params, id)
    }

    /// A number of tokens as the pages show it, the same in one size beside
    /// it. While no model has a size, nothing is in one size.
    #[must_use]
    pub fn amount(&self, both: Both) -> Amount {
        if self.sizes.one.is_none() {
            return Amount::tokens(both.n);
        }
        let without = crate::labels::unsized_names(self, both.without);
        // Nothing left out and nothing sized is nothing at all: 0 in any size.
        let one = both.one.or(without.is_empty().then_some(0.0));
        Amount::sized(both.n, one, &without)
    }

    /// A sentence with numbers of tokens in it, said in each size.
    #[must_use]
    pub fn twice(&self, form: impl Fn(Size) -> String) -> Twice {
        Twice::say(self.sizes.one.is_some(), form)
    }
}

fn row<'a>(params: &'a Params, id: Option<&str>) -> Option<&'a Model> {
    params
        .models
        .iter()
        .find(|model| Some(model.id.as_str()) == id)
}

/// The name of each product's main line, as far as it is known.
fn mains(outside: &Outside, params: &Params) -> HashMap<Text, String> {
    let named = outside.products.repositories(params);
    let read = named.filter_map(|(product, repository)| {
        let line = outside.lines.get(&repository.common)?.last()?;
        Some((product, line.name.clone()))
    });
    read.collect()
}

/// The replies of one session, in the order they began.
fn replies<'a>(
    name: &'a SessionName,
    session: &'a Session,
    work: &Work<'a>,
    mains: &HashMap<Text, String>,
) -> Vec<Worked<'a>> {
    let mut calls = calls(session);
    let in_window = |reply: &&Reply| reply.last >= work.from;
    let mut ordered: Vec<&Reply> = session.replies.values().filter(in_window).collect();
    ordered.sort_by_key(|reply| (reply.piece.at, &reply.piece.id));
    let products = products(&ordered, work);
    let mut model = None;
    let mut ends: HashMap<&Option<Text>, DateTime<Utc>> = HashMap::new();
    let mut worked = Vec::with_capacity(ordered.len());
    for (reply, product) in ordered.into_iter().zip(products) {
        let piece = &reply.piece;
        let mind = mind(piece, model.as_ref());
        model = Some(mind.clone());
        let main = product.as_ref().and_then(|product| mains.get(product));
        let branch = piece.branch.as_deref();
        let patterns = &work.params.task_patterns;
        let task = branch.and_then(|b| task_of(b, main.map(String::as_str), patterns));
        let before = ends.insert(&piece.helper, reply.last);
        let model_time = model_time(session, reply, before);
        let slept = is_asleep(model_time, piece.tokens.written);
        let calls: Vec<Called<'_>> = calls.remove(&piece.id).into_iter().flatten().collect();
        worked.push(Worked {
            session: name,
            reply,
            place: Place { product, task },
            scale: Scale::Without(0),
            model_time: if slept { TimeDelta::zero() } else { model_time },
            command_time: command_time(reply, &calls, &work.params.asking),
            slept,
            calls,
            mind,
        });
    }
    worked
}

/// Who wrote a reply; one that does not say it is of the one before it.
fn mind(piece: &Piece, before: Option<&Mind>) -> Mind {
    match (&piece.model, before) {
        (None, Some(before)) => before.clone(),
        (model, _) => Mind {
            model: model.clone(),
            effort: piece.effort.clone(),
        },
    }
}

/// The product of each reply: the one most of its folders are in; without a
/// folder, that of the nearest reply within an hour that has one.
fn products(replies: &[&Reply], work: &Work<'_>) -> Vec<Option<Text>> {
    let own: Vec<Option<Text>> = replies
        .iter()
        .map(|reply| product(&reply.piece, work))
        .collect();
    let named: Vec<(DateTime<Utc>, &Text)> = replies
        .iter()
        .zip(&own)
        .filter_map(|(reply, product)| Some((reply.piece.at, product.as_ref()?)))
        .collect();
    let near = |reply: &Reply| {
        let at = reply.piece.at;
        let after = named.partition_point(|(named_at, _)| *named_at < at);
        let sides = [after.checked_sub(1), Some(after)];
        let of = |place: Option<usize>| named.get(place?);
        let far = |(named_at, _): &&(DateTime<Utc>, &Text)| (*named_at - at).abs();
        let nearest = sides.into_iter().filter_map(of).min_by_key(far)?;
        (far(&nearest) <= NEAR).then(|| nearest.1.clone())
    };
    let pairs = replies.iter().zip(&own);
    pairs
        .map(|(reply, own)| match own {
            Some(own) => Some(own.clone()),
            None if reply.piece.folders.is_empty() => near(reply),
            None => None,
        })
        .collect()
}

fn product(piece: &Piece, work: &Work<'_>) -> Option<Text> {
    let mut times: Vec<(Text, u64)> = Vec::new();
    for folder in &piece.folders {
        let Some((product, _)) = work.outside.products.of(folder, work.params) else {
            continue;
        };
        match times.iter_mut().find(|(named, _)| *named == product) {
            Some((_, times)) => *times += 1,
            None => times.push((product, 1)),
        }
    }
    let most = times.iter().map(|(_, times)| *times).max()?;
    let first = times.into_iter().find(|(_, times)| *times == most);
    first.map(|(product, _)| product)
}

/// Every call of a session by its reply, in their order.
fn calls(session: &Session) -> HashMap<Text, Vec<Called<'_>>> {
    let known = session.calls.iter().filter_map(|(id, call)| {
        let asked = call.asked.as_ref()?;
        let done = call.done.as_ref();
        Some((id, Called { asked, done }))
    });
    let mut all: Vec<(&Text, Called<'_>)> = known.collect();
    all.sort_by_key(|(id, called)| (called.asked.place, called.asked.at, *id));
    give_results(session, &mut all);
    let mut by_reply: HashMap<Text, Vec<Called<'_>>> = HashMap::new();
    for (_, called) in all {
        by_reply
            .entry(called.asked.reply.clone())
            .or_default()
            .push(called);
    }
    by_reply
}

/// A result that names no call is of the newest reply before it that has
/// calls: the first result of its first call, and so on. So a call that was
/// broken off takes no result of a later reply.
fn give_results<'a>(session: &'a Session, all: &mut [(&Text, Called<'a>)]) {
    let mut waiting: BTreeMap<i64, VecDeque<&mut Called<'a>>> = BTreeMap::new();
    for (_, called) in all {
        if let Some((step, _)) = called.asked.place {
            waiting.entry(step).or_default().push_back(called);
        }
    }
    for (place, given) in &session.loose {
        let newest = waiting.range_mut(..place).next_back();
        if let Some(called) = newest.and_then(|(_, calls)| calls.pop_front()) {
            called.done = given.done();
        }
    }
}

/// From the line that asked for a reply to its last block. `before` is when the
/// reply before it ended: the model did not write the two at once.
fn model_time(session: &Session, reply: &Reply, before: Option<DateTime<Utc>>) -> TimeDelta {
    let at = reply.piece.at;
    let prompts = session.prompted.get(&reply.piece.helper);
    let prompt = prompts.and_then(|times| times.range(..=at).next_back().copied());
    let asked = prompt.max(before.filter(|end| *end <= at)).unwrap_or(at);
    reply.last - asked
}

fn is_asleep(time: TimeDelta, written: u64) -> bool {
    time > ASLEEP_AFTER && (written as f64) < ASLEEP_UNDER * time.as_seconds_f64()
}

/// From a reply's last block to the last result of its calls; none when the
/// first call asks the operator.
fn command_time(reply: &Reply, calls: &[Called<'_>], asking: &[String]) -> TimeDelta {
    if calls.first().is_some_and(|called| asks(called, asking)) {
        return TimeDelta::zero();
    }
    let results = calls.iter().filter_map(|called| called.done);
    let last = results.map(|done| done.at).max();
    last.map_or_else(TimeDelta::zero, |at| {
        (at - reply.last).max(TimeDelta::zero())
    })
}

/// Whether a call waits for the operator's yes.
fn asks(called: &Called<'_>, asking: &[String]) -> bool {
    asking.iter().any(|tool| **tool == *called.asked.tool)
}

/// The turns of a session from `from` on, each with the first reply after it.
fn turns<'a>(
    (name, session): (&'a SessionName, &'a Session),
    replies: &[Worked<'a>],
    from: DateTime<Utc>,
) -> Vec<Turned<'a>> {
    let is_own = |worked: &&Worked<'a>| worked.reply.piece.helper.is_none();
    let own: Vec<&Worked<'a>> = replies.iter().filter(is_own).collect();
    let turned = |(at, text): &'a (DateTime<Utc>, Text)| {
        let first = own.partition_point(|worked| worked.at() < *at);
        let answer = own.get(first);
        Turned {
            at: *at,
            text,
            session: name,
            mind: answer.map(|worked| worked.mind.clone()),
            place: answer.map_or_else(Place::default, |worked| worked.place.clone()),
        }
    };
    let in_window = session.turns.iter().filter(|(at, _)| *at >= from);
    in_window.map(turned).collect()
}

/// The last reply of the session's own agent.
fn last_own<'w, 'a>(replies: &'w [Worked<'a>]) -> Option<&'w Worked<'a>> {
    let mut newest_first = replies.iter().rev();
    newest_first.find(|worked| worked.reply.piece.helper.is_none())
}

/// The calls that may still run: those without a result of the last reply,
/// unless the operator stopped the agent since.
fn open_calls<'a>(session: &Session, replies: &[Worked<'a>]) -> Vec<Called<'a>> {
    let Some(last) = last_own(replies) else {
        return Vec::new();
    };
    if session.stops.last().is_some_and(|stop| *stop >= last.at()) {
        return Vec::new();
    }
    let calls = last.calls.iter().filter(|called| called.done.is_none());
    calls.copied().collect()
}

/// What the last lines of a session say.
fn last_of(
    at: DateTime<Utc>,
    session: &Session,
    replies: &[Worked<'_>],
    asking: &[String],
) -> Last {
    let last = last_own(replies);
    let prompts = session.prompted.get(&None).and_then(BTreeSet::last);
    let ended = last.filter(|last| last.reply.piece.ends_turn);
    let open = open_calls(session, replies);
    let asks = |called: &&Called<'_>| asks(called, asking);
    Last {
        at,
        turn_ended: ended.is_some_and(|last| prompts.is_none_or(|p| *p <= last.reply.last)),
        asks: open.iter().any(|called| asks(&called)),
        works: open.iter().any(|called| !asks(&called)),
    }
}

#[cfg(test)]
#[path = "tests/work.rs"]
mod tests;
