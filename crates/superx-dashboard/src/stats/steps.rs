//! The calls of a range in the order of time, each with what every section
//! asks of it.

use chrono::{DateTime, Utc};

use crate::change::Change;
use crate::did::Ship;
use crate::facts::{Tests, Text};
use crate::tasks;
use crate::today::boxes::is_refused;
use crate::work::{Called, Seen, Work, Worked};

use super::texts::{self, Known};

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It was answered.
    Answered,
    /// It failed.
    Failed,
    /// It was refused, and so did not run.
    Refused,
    /// There is no answer yet.
    Open,
}

/// One call.
#[derive(Debug, Clone)]
pub struct Step<'w, 'a> {
    /// Its session.
    pub seen: &'w Seen<'a>,
    /// The reply that made it.
    pub worked: &'w Worked<'a>,
    /// The call.
    pub called: Called<'a>,
    /// Whether the operator wrote not long before it.
    pub is_asked: bool,
    /// What it changed.
    pub change: Option<Change<'a>>,
    /// How it ended.
    pub end: End,
    /// The tests it ran.
    pub tests: Option<Tests>,
    /// What is known of the texts it changed.
    pub known: Known,
}

impl<'a> Step<'_, 'a> {
    /// When it was made.
    #[must_use]
    pub fn at(&self) -> DateTime<Utc> {
        self.called.asked.at
    }

    /// The programs it ran; none for one that was refused.
    pub fn labels(&self) -> impl Iterator<Item = &'a Text> {
        let shell = self.called.asked.did.shell.as_deref();
        let ran = shell.filter(|_| self.end != End::Refused);
        ran.into_iter().flat_map(|shell| &shell.labels)
    }

    /// Whether it tested or built, and ran.
    #[must_use]
    pub fn verifies(&self) -> bool {
        let shell = self.called.asked.did.shell.as_deref();
        shell.is_some_and(|shell| shell.verifies && self.end != End::Refused)
    }

    /// What it shipped.
    #[must_use]
    pub fn shipped(&self) -> Vec<Ship> {
        let shell = self.called.asked.did.shell.as_deref();
        let (Some(shell), Some(done)) = (shell, self.called.done) else {
            return Vec::new();
        };
        if self.end == End::Refused {
            return Vec::new();
        }
        let printed = done.printed.as_deref();
        let shipped = crate::did::shipped::each(shell, printed, done.error.is_some());
        shipped.into_iter().map(|(ship, _)| ship).collect()
    }
}

/// The replies and calls of a range.
pub struct Span<'w, 'a> {
    /// The facts it is of.
    pub work: &'w Work<'a>,
    /// Its first moment.
    pub from: DateTime<Utc>,
    /// Its replies, in the order of time, each with its session.
    pub replies: Vec<(&'w Seen<'a>, &'w Worked<'a>)>,
    /// Its calls, in the order of time.
    pub steps: Vec<Step<'w, 'a>>,
}

impl<'w, 'a> Span<'w, 'a> {
    /// What began at `from` or after.
    #[must_use]
    pub fn of(work: &'w Work<'a>, from: DateTime<Utc>) -> Self {
        let mut replies = Vec::new();
        for seen in &work.sessions {
            let own = work.replies_of(seen).iter();
            let new = own.filter(|worked| worked.at() >= from);
            replies.extend(new.map(|worked| (seen, worked)));
        }
        replies.sort_by_key(|(_, worked)| worked.at());
        let calls = replies.iter().flat_map(|(seen, worked)| {
            let calls = worked.calls.iter();
            calls.map(|called| step(work, seen, worked, *called))
        });
        let mut steps: Vec<Step<'w, 'a>> = calls.collect();
        steps.sort_by_key(Step::at);
        texts::know(&mut steps);
        texts::made(work, &mut steps);
        Self {
            work,
            from,
            replies,
            steps,
        }
    }

    /// When each message of the range was written, with its session: a reply,
    /// whose lines are many, once.
    pub fn messages(
        &self,
    ) -> impl Iterator<Item = (DateTime<Utc>, &'w Seen<'a>, u64)> + use<'_, 'w, 'a> {
        let from = self.from;
        let own = self
            .replies
            .iter()
            .map(|(seen, worked)| (worked.at(), *seen, 1));
        let others = self.work.sessions.iter().flat_map(move |seen| {
            let messages = seen.facts.messages.range(from..);
            messages.map(move |(at, n)| (*at, seen, *n))
        });
        own.chain(others)
    }

    /// The operator's turns of the range.
    pub fn turns(&self) -> u64 {
        let new = self.work.turns.iter().filter(|turn| turn.at >= self.from);
        crate::len64(new.count())
    }
}

fn step<'w, 'a>(
    work: &'w Work<'a>,
    seen: &'w Seen<'a>,
    worked: &'w Worked<'a>,
    called: Called<'a>,
) -> Step<'w, 'a> {
    let end = match called.done {
        None => End::Open,
        Some(done) if is_refused(done, work.params) => End::Refused,
        Some(done) if done.error.is_some() => End::Failed,
        Some(_) => End::Answered,
    };
    let within = work.params.spans.steering_secs;
    Step {
        seen,
        worked,
        is_asked: seen.facts.is_steered(called.asked.at, within),
        change: Change::of(work, &called),
        end,
        tests: tasks::tests(&called, work.params),
        known: Known::default(),
        called,
    }
}
