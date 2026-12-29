//! Which session a captured line is of.

use std::collections::HashMap;

use superx_jeffe::value::{RecordId, Uuid};
use superx_jeffe::{LineText, NamedSession};

use crate::facts::SessionName;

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
}
