//! A made-up world for the tests of the pages: sessions, products and what the
//! other sources say, each put in by one line of a test.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use superx_jeffe::value::Uuid;

use crate::did::Did;
use crate::facts::{Act, Asked, Done, Fact, Facts, Line, Piece, SessionName, Text, Tokens, Wrote};
use crate::git::{Commit, MainLine};
use crate::hub::Hub;
use crate::outside::Outside;
use crate::params::{resolve, Params};
use crate::product::Products;
use crate::signs::Heard;
use crate::time::Zone;
use crate::who::Whos;
use crate::work::Work;

/// So many seconds from noon of 2026-12-26, the day the tests are at.
pub(crate) fn at(secs: i64) -> DateTime<Utc> {
    let noon: DateTime<Utc> = "2026-12-26T12:00:00Z".parse().unwrap();
    noon + TimeDelta::seconds(secs)
}

/// The id of a row, where any will do.
pub(crate) fn row() -> Uuid {
    "00000000-0000-0000-0000-000000000001".parse().unwrap()
}

/// So many seconds.
pub(crate) fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// The parameters when none is set.
pub(crate) fn fallbacks() -> Params {
    resolve(&HashMap::new()).unwrap().params
}

pub(crate) const DAY: i64 = 86_400;

pub(crate) fn zone() -> Zone {
    Zone::Fixed(FixedOffset::east_opt(0).unwrap())
}

pub(crate) struct Made {
    pub facts: Facts,
    pub outside: Outside,
    pub params: Params,
}

/// A reply of the session `one` in no folder, that read and wrote nothing.
pub(crate) fn piece(id: &str, secs: i64) -> Piece {
    Piece {
        id: id.into(),
        at: at(secs),
        helper: None,
        model: Some("claude-opus-5-6".into()),
        effort: Some("high".into()),
        folders: Vec::new(),
        branch: None,
        tokens: Tokens::default(),
        wrote: Wrote::default(),
        ends_turn: false,
    }
}

/// A reply of the model `model` that wrote `chars` characters of text in
/// `written` tokens, without a call and without thinking.
pub(crate) fn text_alone(model: &str, chars: u64, written: u64) -> impl FnOnce(&mut Piece) {
    let model: Text = model.into();
    move |piece| {
        piece.model = Some(model);
        piece.tokens.written = written;
        piece.tokens.thinking = Some(0);
        piece.wrote.chars = chars;
    }
}

/// What came back at `secs`.
pub(crate) fn done(secs: i64) -> Done {
    Done {
        at: at(secs),
        chars: 10,
        error: None,
        cargo: None,
        pytest: None,
        edit: None,
        printed: None,
        heard: Heard::default(),
        row: row(),
    }
}

/// A commit of this id, tree and subject that brought so many lines.
pub(crate) fn commit((id, tree): (&str, &str), secs: i64, subject: &str, added: u64) -> Commit {
    Commit {
        id: id.into(),
        tree: tree.into(),
        parents: vec!["p".into()],
        files: Vec::new(),
        author: "Ann".into(),
        at: at(secs),
        subject: subject.into(),
        body: String::new(),
        added,
        removed: 0,
    }
}

/// A command the reply `reply` ran.
pub(crate) fn asked(reply: &str, secs: i64, command: &str) -> Asked {
    Asked {
        reply: reply.into(),
        at: at(secs),
        place: None,
        tool: "Bash".into(),
        act: Act::Run,
        said: None,
        command: Some(command.into()),
        file: None,
        did: Did::default(),
    }
}

impl Made {
    /// A world of which the last 30 days are read, unless its test says more.
    pub(crate) fn new() -> Self {
        let mut params = fallbacks();
        params.days = 30;
        Self {
            facts: Facts::default(),
            outside: Outside::default(),
            params,
        }
    }

    /// Folders, each `/w/NAME`, that are repositories on this Mac.
    pub(crate) fn products(&mut self, names: &[&str]) {
        self.outside.products = Products::made(names);
    }

    /// What git says of the main line of a product of [`Self::products`].
    pub(crate) fn main_line(&mut self, name: &str, line: MainLine) {
        let known = self.outside.lines.entry(format!("/w/{name}/.git").into());
        known
            .or_default()
            .take(Ok(line), at(-DAY), self.params.paces.git);
    }

    /// What GitHub says of it.
    pub(crate) fn hub(&mut self, name: &str, hub: Hub) {
        let known = self.outside.hubs.entry(format!("ann/{name}"));
        known
            .or_default()
            .take(Ok(hub), at(-DAY), self.params.paces.github);
    }

    /// Both fail at `secs`.
    pub(crate) fn fail(&mut self, name: &str, secs: i64, why: &str) {
        let line = self.outside.lines.entry(format!("/w/{name}/.git").into());
        line.or_default()
            .take(Err(why.into()), at(secs), self.params.paces.git);
        let hub = self.outside.hubs.entry(format!("ann/{name}"));
        hub.or_default()
            .take(Err(why.into()), at(secs), self.params.paces.github);
    }

    pub(crate) fn say(&mut self, session: &str, secs: i64, facts: Vec<Fact>) {
        let name = SessionName::parse(&format!("claude_code/{session}")).unwrap();
        let at = Some(at(secs));
        self.facts.put(
            &name,
            Line {
                mark: None,
                at,
                step: None,
                whos: Whos::default(),
                facts,
            },
        );
    }

    /// A reply of `session`, `change`d from one of [`piece`].
    pub(crate) fn reply(
        &mut self,
        session: &str,
        (id, secs): (&str, i64),
        change: impl FnOnce(&mut Piece),
    ) {
        let mut piece = piece(id, secs);
        change(&mut piece);
        self.say(session, secs, vec![Fact::Reply(piece)]);
    }

    /// A turn of the operator, which the next reply answers.
    pub(crate) fn turn(&mut self, session: &str, secs: i64, text: &str) {
        let facts = vec![
            Fact::Prompted(None, at(secs)),
            Fact::Turn(at(secs), text.into()),
        ];
        self.say(session, secs, facts);
    }

    /// A call of the reply `reply`, and its result when it has one.
    pub(crate) fn call(&mut self, session: &str, id: &str, asked: Asked, result: Option<Done>) {
        let secs = (asked.at - at(0)).num_seconds();
        self.say(session, secs, vec![Fact::Asked(id.into(), asked)]);
        if let Some(done) = result {
            let secs = (done.at - at(0)).num_seconds();
            let facts = vec![Fact::Prompted(None, done.at), Fact::Done(id.into(), done)];
            self.say(session, secs, facts);
        }
    }

    pub(crate) fn work(&self, secs: i64) -> Work<'_> {
        Work::at((at(secs), zone()), &self.facts, &self.outside, &self.params)
    }
}

/// In the folder and on the branch of a product.
pub(crate) fn on(product: &str, branch: &str) -> impl FnOnce(&mut Piece) {
    let (folder, branch): (Text, Text) = (format!("/w/{product}").into(), branch.into());
    move |piece| {
        piece.folders = vec![folder];
        piece.branch = Some(branch);
    }
}
