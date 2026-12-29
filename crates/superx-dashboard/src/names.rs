//! Which session a captured line is of.

use std::collections::{HashMap, HashSet};

use superx_jeffe::value::{RecordId, Uuid};
use superx_jeffe::{LineText, NamedSession};

use crate::batches::is_of_talk;
use crate::facts::SessionName;
use crate::held::Owned;
use crate::instead::kind_of;

/// Whose a line is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    /// This session's.
    Session(SessionName),
    /// A session's whose name is not of the form `AGENT/KEY`.
    Unnamed,
    /// Not known yet: its session's name was not read.
    NotKnown,
}

/// The lines of a batch, by whose they are. Those not known yet are in none.
#[derive(Default)]
pub struct Sorted {
    /// Those of a session.
    pub owned: Vec<Owned>,
    /// How many are of sessions whose names say no agent.
    pub unnamed: u64,
    /// How many are of no session and give no facts: files an agent keeps for
    /// itself, as its memory, notes of the capture, and lines that name none.
    pub of_none: u64,
    /// The rows of all these.
    pub read: HashSet<Uuid>,
    /// Lines that give no facts, whose owner has no name so far: most likely
    /// they are of no session.
    pub beside: HashSet<Uuid>,
}

/// The names the sessions were given.
#[derive(Debug, Clone, Default)]
pub struct Names {
    of: HashMap<RecordId, Option<SessionName>>,
    by_key: HashMap<String, SessionName>,
    last: Option<Uuid>,
}

impl Names {
    /// Takes names given; the last one given holds.
    pub fn take(&mut self, named: Vec<NamedSession>) {
        for NamedSession { id, entity, name } in named {
            let name = SessionName::parse(&name);
            if let Some(name) = &name {
                self.by_key.insert(name.key.to_string(), name.clone());
            }
            self.of.insert(entity, name);
            self.last = self.last.max(Some(id));
        }
    }

    /// The row the last name came from.
    #[must_use]
    pub fn last(&self) -> Option<Uuid> {
        self.last
    }

    /// Whose the line is: by the key an event says, else by the entity.
    #[must_use]
    pub fn whose(&self, line: &LineText) -> Whose {
        let by_key = line.key.as_ref().and_then(|key| self.by_key.get(key));
        if let Some(name) = by_key {
            return Whose::Session(name.clone());
        }
        match line.session.as_ref().map(|entity| self.of.get(entity)) {
            Some(Some(Some(name))) => Whose::Session(name.clone()),
            Some(Some(None)) => Whose::Unnamed,
            Some(None) | None => Whose::NotKnown,
        }
    }
}

impl Names {
    /// Sorts the texts of a batch. A session has its name before its first row
    /// is written: such a line whose owner has none when it is asked for again,
    /// which `is_again` says, is of no session.
    #[must_use]
    pub fn sort(&self, texts: Vec<LineText>, is_again: impl Fn(Uuid) -> bool) -> Sorted {
        let mut sorted = Sorted::default();
        for line in texts {
            let kind = kind_of(line.event.as_deref(), line.kind.as_deref());
            let is_beside = !is_of_talk(kind);
            let id = line.id;
            match self.whose(&line) {
                Whose::Session(session) => sorted.owned.push(Owned { session, line }),
                Whose::Unnamed => sorted.unnamed += 1,
                Whose::NotKnown if is_beside && is_again(id) => sorted.of_none += 1,
                Whose::NotKnown if is_beside => {
                    sorted.beside.insert(id);
                    continue;
                }
                Whose::NotKnown => continue,
            }
            sorted.read.insert(id);
        }
        sorted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        format!("{n:032x}").parse().expect("an id")
    }

    fn entity(n: u128) -> RecordId {
        RecordId::new("entity", id(n))
    }

    fn line(session: Option<u128>, key: Option<&str>) -> LineText {
        LineText {
            id: id(99),
            event: None,
            session: session.map(entity),
            key: key.map(ToString::to_string),
            role: None,
            kind: None,
            text: None,
            instead: None,
        }
    }

    #[test]
    fn a_line_is_the_sessions_its_key_says_else_the_one_its_entity_is() {
        let mut names = Names::default();
        let named = |n, name: &str| NamedSession {
            id: id(n),
            entity: entity(n),
            name: name.to_string(),
        };
        names.take(vec![
            named(1, "claude_code/a"),
            named(3, "antigravity/b"),
            named(2, "odd"),
        ]);
        let of = |name: &str| Whose::Session(SessionName::parse(name).expect("a name"));
        assert_eq!(names.whose(&line(Some(1), None)), of("claude_code/a"));
        assert_eq!(names.whose(&line(Some(1), Some("b"))), of("antigravity/b"));
        assert_eq!(names.whose(&line(Some(3), Some("x"))), of("antigravity/b"));
        assert_eq!(names.whose(&line(Some(2), None)), Whose::Unnamed);
        assert_eq!(names.whose(&line(Some(4), None)), Whose::NotKnown);
        assert_eq!(names.whose(&line(None, None)), Whose::NotKnown);
        assert_eq!(names.last(), Some(id(3)));
    }

    #[test]
    fn a_file_without_a_session_is_of_none_once_it_was_asked_for_again() {
        let mut other = line(Some(4), None);
        other.id = id(98);
        let mut file = line(Some(4), None);
        file.kind = Some("file".to_string());
        let sort = |is_again: bool| {
            let sorted = Names::default().sort(vec![other.clone(), file.clone()], |_| is_again);
            (sorted.of_none, sorted.read, sorted.beside)
        };
        let (none, the_file) = (HashSet::new(), HashSet::from([id(99)]));
        assert_eq!(sort(false), (0, none.clone(), the_file.clone()));
        assert_eq!(sort(true), (1, the_file, none), "the other waits");
    }
}
