//! How many rows were captured in each hour, of which kind and by whom.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};

use crate::facts::{Fact, Line, Text};

/// Whose line a message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The model's.
    Assistant,
    /// A tool's answer.
    Tool,
    /// The operator's, or what stands where theirs would.
    User,
}

impl Role {
    /// Every one, in the order the page names them.
    pub const EVERY: [Self; 3] = [Self::Tool, Self::Assistant, Self::User];

    /// Its name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Assistant => "assistant",
            Self::Tool => "tool",
            Self::User => "user",
        }
    }

    /// Whose a line is, by what it says.
    fn of(line: &Line) -> Self {
        let is = |such: fn(&Fact) -> bool| line.facts.iter().any(such);
        if is(|fact| matches!(fact, Fact::Reply(_))) {
            Self::Assistant
        } else if is(|fact| matches!(fact, Fact::Done(..) | Fact::Loose(..))) {
            Self::Tool
        } else {
            Self::User
        }
    }
}

/// The rows of a conversation's lines, among the kinds.
pub const MESSAGE: &str = "message";

/// Rows, by the hour since 1970.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    kinds: BTreeMap<(i64, Text), u64>,
    messages: BTreeMap<(i64, Text, Role), u64>,
}

const HOUR: TimeDelta = TimeDelta::hours(1);

pub(crate) fn hour(at: DateTime<Utc>) -> i64 {
    at.timestamp().div_euclid(HOUR.num_seconds())
}

/// When an hour since 1970 began.
#[must_use]
pub fn start(hour: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(hour.saturating_mul(HOUR.num_seconds()), 0)
        .unwrap_or(DateTime::UNIX_EPOCH)
}

impl Rows {
    /// Counts a row of this kind.
    pub fn add(&mut self, at: DateTime<Utc>, kind: &str) {
        *self.kinds.entry((hour(at), kind.into())).or_default() += 1;
    }

    /// Counts one row of this kind; a row without a time is in no hour.
    pub fn add_timed(&mut self, at: Option<DateTime<Utc>>, kind: &str) {
        if let Some(at) = at {
            self.add(at, kind);
        }
    }

    /// Counts the line of a message of `agent`; one without its time is none.
    pub fn say(&mut self, agent: &Text, line: &Line) {
        let Some(at) = line.at else { return };
        self.add(at, MESSAGE);
        let whose = (hour(at), agent.clone(), Role::of(line));
        *self.messages.entry(whose).or_default() += 1;
    }

    /// Lets go of the hours that ended before `from`.
    pub fn forget(&mut self, from: DateTime<Utc>) {
        let first = hour(from);
        self.kinds.retain(|(hour, _), _| *hour >= first);
        self.messages.retain(|(hour, ..), _| *hour >= first);
    }

    /// When the first hour that has a row began; none without a row.
    #[must_use]
    pub fn first(&self) -> Option<DateTime<Utc>> {
        self.kinds.keys().next().map(|(hour, _)| start(*hour))
    }

    /// The rows of each hour and kind: when the hour began, the kind, how many.
    pub fn kinds(&self) -> impl Iterator<Item = (DateTime<Utc>, &Text, u64)> {
        self.kinds
            .iter()
            .map(|((hour, kind), n)| (start(*hour), kind, *n))
    }

    /// The messages of each hour, agent and speaker.
    pub fn messages(&self) -> impl Iterator<Item = (DateTime<Utc>, &Text, Role, u64)> {
        let all = self.messages.iter();
        all.map(|((hour, agent, role), n)| (start(*hour), agent, *role, *n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::at;

    #[test]
    fn a_row_counts_in_its_hour_and_a_message_by_who_speaks() {
        let mut rows = Rows::default();
        rows.add(at(10), "attachment");
        let line = Line {
            at: Some(at(3700)),
            facts: vec![Fact::Turn(at(3700), "go".into())],
            mark: None,
            step: None,
            whos: crate::who::Whos::default(),
        };
        rows.say(&"claude_code".into(), &line);
        rows.say(&"claude_code".into(), &Line { at: None, ..line });
        let kinds: Vec<_> = rows.kinds().map(|(at, kind, n)| (at, &**kind, n)).collect();
        assert_eq!(kinds, [(at(0), "attachment", 1), (at(3600), MESSAGE, 1)]);
        rows.forget(at(3600));
        assert_eq!(rows.kinds().count(), 1);
        let said: Vec<_> = rows.messages().map(|(_, _, role, n)| (role, n)).collect();
        assert_eq!(said, [(Role::User, 1)]);
    }
}
