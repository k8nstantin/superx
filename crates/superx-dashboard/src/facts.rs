//! What is held in memory: the facts the captured lines give, by session.
//!
//! A fact is put in where it belongs and never depends on what came before
//! it, so the same lines give the same facts in whatever batches they come. A
//! line that is there twice gives its facts once. What the facts mean is not
//! said here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use superx_jeffe::value::Uuid;

use crate::did::{Did, Edit, Printed};
use crate::marks::{Mark, Marks};
use crate::rows::Rows;
use crate::signs::Heard;
use crate::time::{window, Zone};
use crate::who::Whos;

/// A text that many facts share.
pub type Text = Arc<str>;

/// A session: `AGENT/KEY`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionName {
    /// The agent, as its adapter names it.
    pub agent: Text,
    /// The agent's own key for the session.
    pub key: Text,
}

impl SessionName {
    /// The session `AGENT/KEY` names; none for a text of another form.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let (agent, key) = name.split_once('/')?;
        (!agent.is_empty() && !key.is_empty()).then(|| Self {
            agent: agent.into(),
            key: key.into(),
        })
    }
}

impl std::fmt::Display for SessionName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.agent, self.key)
    }
}

/// The tokens of one reply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    /// Sent and not in the store.
    pub new: u64,
    /// Read from the store.
    pub cached: u64,
    /// Put into the store for an hour.
    pub stored_hour: u64,
    /// Put into the store for five minutes.
    pub stored_five: u64,
    /// Written by the model, its thinking among them.
    pub written: u64,
    /// Of those written, the thinking; none when the lines do not say it.
    pub thinking: Option<u64>,
}

impl Tokens {
    /// Everything put into the store.
    #[must_use]
    pub fn stored(&self) -> u64 {
        self.stored_hour.saturating_add(self.stored_five)
    }

    /// Everything the model read, which is the context of the reply.
    #[must_use]
    pub fn read(&self) -> u64 {
        self.new
            .saturating_add(self.cached)
            .saturating_add(self.stored())
    }
}

/// What a reply wrote, as far as the size of a token asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wrote {
    /// The characters of its text.
    pub chars: u64,
    /// Whether it called a tool.
    pub called: bool,
    /// Whether its lines hold thinking, for an agent whose lines do not count
    /// the tokens of it; none for an agent whose lines do ([`Tokens::thinking`]).
    pub thought: Option<bool>,
}

impl Wrote {
    /// Takes in another line of the same reply.
    fn join(&mut self, more: Self) {
        self.chars = self.chars.saturating_add(more.chars);
        self.called |= more.called;
        self.thought = match (self.thought, more.thought) {
            (Some(one), Some(other)) => Some(one || other),
            (one, other) => one.or(other),
        };
    }
}

/// One line of a reply: its blocks come one to a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The reply's id.
    pub id: Text,
    /// When the line was written.
    pub at: DateTime<Utc>,
    /// The helper agent that wrote it; none for the session's own agent.
    pub helper: Option<Text>,
    /// The model; none when the line does not say it.
    pub model: Option<Text>,
    /// The effort asked of it.
    pub effort: Option<Text>,
    /// The folder it worked in, or every one its calls name.
    pub folders: Vec<Text>,
    /// The branch.
    pub branch: Option<Text>,
    /// Its tokens, as this line counts them.
    pub tokens: Tokens,
    /// What it wrote; of a reply, what all its lines wrote together.
    pub wrote: Wrote,
    /// Whether the agent ended its turn with it.
    pub ends_turn: bool,
}

/// What a call does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// It runs a command.
    Run,
    /// It writes a file.
    Edit,
    /// It reads a file.
    Read,
    /// Anything else.
    Other,
}

/// A call as the model made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The reply that made it.
    pub reply: Text,
    /// When.
    pub at: DateTime<Utc>,
    /// Its place among the calls of one session, where results name none.
    pub place: Option<(i64, usize)>,
    /// The tool's own name.
    pub tool: Text,
    /// What it does.
    pub act: Act,
    /// How the model describes it.
    pub said: Option<Text>,
    /// The command it runs.
    pub command: Option<Text>,
    /// The file it is about.
    pub file: Option<Text>,
    /// What it does to files and what it ships, as far as it says so.
    pub did: Did,
}

/// How many tests a text says passed and failed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tests {
    /// Passed.
    pub passed: u64,
    /// Failed.
    pub failed: u64,
}

/// What came back from a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// When.
    pub at: DateTime<Utc>,
    /// How many characters of text it put into the context.
    pub chars: u64,
    /// The first line of its text, when it is an error: it says who refused.
    pub error: Option<Text>,
    /// The tests a cargo run reports.
    pub cargo: Option<Tests>,
    /// The tests a pytest run would report.
    pub pytest: Option<Tests>,
    /// The lines it changed, when the agent recorded them.
    pub edit: Option<Edit>,
    /// What it says of commits, pushes and pull requests.
    pub printed: Option<Box<Printed>>,
    /// What else its text tells.
    pub heard: Heard,
    /// The row that holds it.
    pub row: Uuid,
}

/// One thing a line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A block of a reply.
    Reply(Piece),
    /// A call the model made, by its id.
    Asked(Text, Asked),
    /// The result of the call of that id.
    Done(Text, Done),
    /// A result that names no call, by its place in the session.
    Loose(i64, Given),
    /// The operator wrote.
    Turn(DateTime<Utc>, Text),
    /// The operator stopped the agent.
    Stopped(DateTime<Utc>),
    /// Something else happened.
    Mark(DateTime<Utc>, Mark),
    /// A pull request of the session: its repository and number.
    Pull(Text, u64),
    /// Something a reply answers, to that helper or to the agent itself.
    Prompted(Option<Text>, DateTime<Utc>),
    /// A message that is no line of a reply.
    Message(DateTime<Utc>),
}

/// What one line gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    /// The line's own identity, by which it counts once.
    pub mark: Option<u128>,
    /// When it was written.
    pub at: Option<DateTime<Utc>>,
    /// Its number, for an agent that numbers its lines.
    pub step: Option<i64>,
    /// What a conversation shows of it.
    pub whos: Whos,
    /// What it says.
    pub facts: Vec<Fact>,
}

impl Line {
    /// The line of a row that is a message: one that holds no line of a reply
    /// is a message of its own.
    #[must_use]
    pub fn of_a_message(mut self) -> Self {
        let is_reply = |fact: &Fact| matches!(fact, Fact::Reply(_));
        if !self.facts.iter().any(is_reply) {
            self.facts.extend(self.at.map(Fact::Message));
        }
        self
    }
}

/// A reply, its lines put together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Its first line; its tokens are those of the line that counts the most.
    pub piece: Piece,
    /// When its last line was written.
    pub last: DateTime<Utc>,
}

/// A call and what came of it, each when it is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Call {
    /// The call.
    pub asked: Option<Asked>,
    /// Its result.
    pub done: Option<Done>,
}

/// A result that names no call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Given {
    /// What the call gave.
    Final(Done),
    /// Nothing yet: since when it runs. A later line can take its place.
    Running(DateTime<Utc>),
}

impl Given {
    fn at(&self) -> DateTime<Utc> {
        match self {
            Self::Final(done) => done.at,
            Self::Running(at) => *at,
        }
    }

    /// What the call gave, when it is final.
    #[must_use]
    pub fn done(&self) -> Option<&Done> {
        match self {
            Self::Final(done) => Some(done),
            Self::Running(_) => None,
        }
    }
}

/// All that is held of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Session {
    /// Its replies, by id.
    pub replies: HashMap<Text, Reply>,
    /// Its calls, by id.
    pub calls: HashMap<Text, Call>,
    /// The results that name no call, by their place.
    pub loose: BTreeMap<i64, Given>,
    /// The operator's turns.
    pub turns: BTreeSet<(DateTime<Utc>, Text)>,
    /// When the operator stopped the agent.
    pub stops: BTreeSet<DateTime<Utc>>,
    /// What else happened, and when.
    pub marks: Marks,
    /// Its pull requests.
    pub pulls: BTreeSet<(Text, u64)>,
    /// What replies answered, for the agent and for each helper.
    pub prompted: HashMap<Option<Text>, BTreeSet<DateTime<Utc>>>,
    /// How many messages that are no reply it has at each time.
    pub messages: BTreeMap<DateTime<Utc>, u64>,
    /// The entity the kernel knows it by.
    pub entity: Option<Uuid>,
    /// Its last line.
    pub last: Option<DateTime<Utc>>,
}

impl Session {
    /// Whether the operator wrote within so many seconds before `at`.
    #[must_use]
    pub fn is_steered(&self, at: DateTime<Utc>, within_secs: u64) -> bool {
        let mut before = self.turns.iter().rev().map(|(turn, _)| *turn);
        let last = before.find(|turn| *turn <= at);
        let ago = last.and_then(|last| (at - last).to_std().ok());
        ago.is_some_and(|ago| ago.as_secs() <= within_secs)
    }

    fn put(&mut self, fact: Fact) {
        match fact {
            Fact::Reply(piece) => self.put_piece(piece),
            Fact::Asked(id, asked) => {
                self.calls.entry(id).or_default().asked = Some(asked);
            }
            Fact::Done(id, done) => {
                self.calls.entry(id).or_default().done = Some(done);
            }
            Fact::Loose(place, result) => {
                let is_final = matches!(result, Given::Final(_));
                if is_final || !self.loose.contains_key(&place) {
                    self.loose.insert(place, result);
                }
            }
            Fact::Turn(at, text) => {
                self.turns.insert((at, text));
            }
            Fact::Stopped(at) => {
                self.stops.insert(at);
            }
            Fact::Mark(at, mark) => self.marks.add(at, mark),
            Fact::Pull(repository, number) => {
                self.pulls.insert((repository, number));
            }
            Fact::Prompted(whom, at) => {
                self.prompted.entry(whom).or_default().insert(at);
            }
            Fact::Message(at) => *self.messages.entry(at).or_default() += 1,
        }
    }

    fn put_piece(&mut self, piece: Piece) {
        let Some(reply) = self.replies.get_mut(&piece.id) else {
            let last = piece.at;
            self.replies.insert(piece.id.clone(), Reply { piece, last });
            return;
        };
        reply.last = reply.last.max(piece.at);
        reply.piece.ends_turn |= piece.ends_turn;
        reply.piece.wrote.join(piece.wrote);
        let weight = |t: &Tokens| (t.written, t.read());
        if weight(&piece.tokens) > weight(&reply.piece.tokens) {
            reply.piece.tokens = piece.tokens;
        }
        reply.piece.at = reply.piece.at.min(piece.at);
    }

    /// Lets go of what is older than `from`; whether anything is left.
    fn forget(&mut self, from: DateTime<Utc>) -> bool {
        self.replies.retain(|_, reply| reply.last >= from);
        self.calls.retain(|_, call| {
            let asked = call.asked.as_ref().map(|asked| asked.at);
            asked.max(call.done.as_ref().map(|done| done.at)) >= Some(from)
        });
        self.loose.retain(|_, result| result.at() >= from);
        self.turns.retain(|(at, _)| *at >= from);
        self.stops.retain(|at| *at >= from);
        self.marks.forget(from);
        for times in self.prompted.values_mut() {
            times.retain(|at| *at >= from);
        }
        self.messages.retain(|at, _| *at >= from);
        self.last >= Some(from)
    }
}

/// What was met and gave no fact.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aside {
    /// Lines there a second time.
    pub twice: u64,
    /// Lines that could not be read, by agent and kind.
    pub unreadable: BTreeMap<String, u64>,
    /// Wanted rows without a text.
    pub without_text: u64,
}

/// Every fact there is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    sessions: BTreeMap<SessionName, Session>,
    /// The session that has a reply: the first it was found in.
    home_of: HashMap<Text, SessionName>,
    seen: HashSet<u128>,
    /// The time of the first line there is.
    first: Option<DateTime<Utc>>,
    /// How many rows there are, by the hour.
    pub rows: Rows,
    /// What was set aside.
    pub aside: Aside,
}

impl Facts {
    /// The first moment of what is held at `now`: of the day of the first
    /// line or row there is, and of one that is `days` days back at most.
    #[must_use]
    pub fn from(&self, zone: Zone, now: DateTime<Utc>, days: u32) -> DateTime<Utc> {
        let window = window(zone, now, days);
        let first = self.first.into_iter().chain(self.rows.first()).min();
        first.map_or(window, |at| window.max(zone.start_of(zone.day(at))))
    }

    /// Puts in what a line of `session` says; not a second time.
    pub fn put(&mut self, session: &SessionName, line: Line) {
        if line.mark.is_some_and(|mark| !self.seen.insert(mark)) {
            self.aside.twice += 1;
            return;
        }
        for fact in line.facts {
            if let Some(owner) = self.owner(session, &fact) {
                self.sessions.entry(owner).or_default().put(fact);
            }
        }
        if let Some(at) = line.at {
            self.first = Some(self.first.map_or(at, |first| first.min(at)));
            let held = self.sessions.entry(session.clone()).or_default();
            held.last = held.last.max(line.at);
        }
    }

    /// The session a fact belongs to: `session`, but for a reply and its calls
    /// that another session had first, which are that one's already.
    fn owner(&mut self, session: &SessionName, fact: &Fact) -> Option<SessionName> {
        let reply = match fact {
            Fact::Reply(piece) => &piece.id,
            Fact::Asked(_, asked) => &asked.reply,
            Fact::Done(..)
            | Fact::Loose(..)
            | Fact::Turn(..)
            | Fact::Stopped(_)
            | Fact::Mark(..)
            | Fact::Pull(..)
            | Fact::Prompted(..)
            | Fact::Message(_) => return Some(session.clone()),
        };
        let home = self
            .home_of
            .entry(reply.clone())
            .or_insert_with(|| session.clone());
        (home == session).then(|| session.clone())
    }

    /// Notes the entity of a session that has facts.
    pub fn know(&mut self, session: &SessionName, entity: Uuid) {
        if let Some(held) = self.sessions.get_mut(session) {
            held.entity = Some(entity);
        }
    }

    /// Counts lines that could not be read; the name they are counted under.
    pub fn unreadable(&mut self, agent: &str, kind: &str, lines: u64) -> String {
        let name = format!("{agent}, {kind}");
        *self.aside.unreadable.entry(name.clone()).or_default() += lines;
        name
    }

    /// The sessions, in the order of their names.
    pub fn sessions(&self) -> impl Iterator<Item = (&SessionName, &Session)> {
        self.sessions.iter()
    }

    /// Lets go of every fact older than `from`.
    pub fn forget(&mut self, from: DateTime<Utc>) {
        self.rows.forget(from);
        self.first = self.first.map(|first| first.max(from));
        self.sessions.retain(|_, session| session.forget(from));
        let sessions = &self.sessions;
        self.home_of.retain(|reply, home| {
            sessions
                .get(home)
                .is_some_and(|session| session.replies.contains_key(reply))
        });
    }
}

#[cfg(test)]
#[path = "tests/facts.rs"]
mod tests;
