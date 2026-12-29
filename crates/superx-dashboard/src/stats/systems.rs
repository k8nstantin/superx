//! The section Systems: the programs, and what the program holds.

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::adapters::Stands;
use crate::rows::{Role, Rows, MESSAGE};
use crate::say::Amount;
use crate::sums::Sum;
use crate::today::Page;

use super::{top, Named, Num};

/// A program the page names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// Its name.
    pub name: String,
    /// What it does.
    pub does: String,
    /// Its port, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// How it is known to run.
    pub known_by: KnownBy,
}

/// How a program is known to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownBy {
    /// It answers the passes of this program: the database.
    Passes,
    /// It is this program.
    Itself,
    /// It is the adapter of this agent, and says so itself.
    Adapter(String),
    /// Something listens at its port.
    Port,
}

impl Program {
    /// Whether it can be known as it says.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.known_by != KnownBy::Port || self.port.is_some()
    }
}

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Systems {
    /// The programs.
    pub programs: Vec<Runs>,
    /// Agents with a message.
    pub agents: Num,
    /// Sessions.
    pub sessions: Num,
    /// Rows captured.
    pub rows: Num,
    /// Those that are messages.
    pub messages: Num,
    /// Tokens written.
    pub written: Amount,
    /// Rows of the last hour.
    pub last_hour: Num,
    /// The kinds of rows that are no messages.
    pub kinds: Vec<Named>,
    /// Whose the messages are.
    pub roles: Vec<Named>,
    /// The tables.
    pub tables: Vec<Named>,
}

/// A program and whether it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Runs {
    /// Its name.
    pub name: String,
    /// What it does.
    pub does: String,
    /// Its port.
    pub port: Option<u16>,
    /// Whether it runs; none when that is not known.
    pub runs: Option<bool>,
}

/// The section, of all that is held.
#[must_use]
pub fn systems(page: &Page<'_, '_>, rows: &Rows) -> Systems {
    let work = page.work;
    let new = |from| rows.kinds().filter(move |(at, ..)| *at >= from);
    let hour = new(work.now - TimeDelta::hours(1));
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    let (mut messages, mut events) = (0, 0);
    for (_, kind, n) in new(work.from) {
        if &**kind == MESSAGE {
            messages += n;
        } else {
            events += n;
            *kinds.entry(kind.replace('_', " ")).or_default() += n;
        }
    }
    let mut roles: BTreeMap<Role, u64> = BTreeMap::new();
    let mut agents = BTreeSet::new();
    for (_, agent, role, n) in rows.messages().filter(|(at, ..)| *at >= work.from) {
        *roles.entry(role).or_default() += n;
        agents.insert(agent);
    }
    let named = |name: &str, n| Named {
        name: name.to_string(),
        whole: name.to_string(),
        n: Num(n),
    };
    let role = |role: Role| named(role.name(), roles.get(&role).copied().unwrap_or(0));
    let written = Sum::of(&work.replies).written_both();
    Systems {
        programs: work
            .params
            .programs
            .iter()
            .map(|program| running(page, program))
            .collect(),
        agents: Num(crate::len64(agents.len())),
        sessions: Num(crate::len64(work.sessions.len())),
        rows: Num(messages + events),
        messages: Num(messages),
        written: work.amount(written),
        last_hour: Num(hour.map(|(_, _, n)| n).sum()),
        kinds: top(kinds, work.params.lists.short),
        roles: Role::EVERY.into_iter().map(role).collect(),
        tables: vec![named("telemetry stream", events), named(MESSAGE, messages)],
    }
}

fn running(page: &Page<'_, '_>, program: &Program) -> Runs {
    let outside = page.work.outside;
    let runs = match &program.known_by {
        KnownBy::Passes => Some(page.going.failing.is_none()),
        KnownBy::Itself => Some(true),
        KnownBy::Adapter(agent) => {
            let known = outside.adapters.get(agent);
            let stands = known.filter(|known| known.failing.is_none());
            stands
                .and_then(|known| known.last())
                .map(|stands| match stands {
                    Stands::UpToDate | Stands::Behind { .. } => true,
                    Stands::Stopped => false,
                })
        }
        KnownBy::Port => program
            .port
            .and_then(|port| outside.ports.get(&port).copied()),
    };
    Runs {
        name: program.name.clone(),
        does: program.does.clone(),
        port: program.port,
        runs,
    }
}
