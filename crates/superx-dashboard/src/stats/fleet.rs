//! The section Fleet and the tables of Productivity: agents, efforts, models,
//! branches, products and sessions side by side.

use std::collections::HashMap;
use std::hash::Hash;

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::facts::{SessionName, Text};
use crate::labels;
use crate::marks::Mark;
use crate::say::Amount;
use crate::work::{Mind, Work, Worked};

use super::group::{groups, Group, Tally};
use super::steps::Span;
use super::{who, Num, Who};

/// The tables.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Fleet {
    /// The agents.
    pub agents: Vec<Group>,
    /// The efforts asked for.
    pub efforts: Vec<Group>,
    /// The models.
    pub models: Vec<Group>,
    /// Each model with each effort.
    pub minds: Vec<Asked>,
    /// The products.
    pub products: Vec<Group>,
    /// The branches, the worst score first.
    pub branches: Vec<Group>,
    /// The sessions with the most messages.
    pub sessions: Vec<Sortie>,
}

/// A model with an effort, and how often the operator broke in on it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Asked {
    /// What it comes to.
    pub group: Group,
    /// Times the operator broke in on its sessions.
    pub stepped_in: Num,
}

/// One session, from its first message in the range to its last.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Sortie {
    /// The session.
    pub who: Who,
    /// `14:05`, the time of its first message.
    pub began: String,
    /// How long it lasted, in seconds.
    pub secs: f64,
    /// Its messages.
    pub messages: Num,
    /// Lines put in.
    pub added: Num,
    /// Tokens written.
    pub written: Amount,
}

/// The branch a table names of a reply without one.
const NO_BRANCH: &str = "no branch";
/// The effort a table names of a reply that says none.
const NO_EFFORT: &str = "not said";

/// The tables of `span`.
#[must_use]
pub fn fleet(span: &Span<'_, '_>) -> Fleet {
    let work = span.work;
    let table = Table::of(span);
    let label = |mind: &Mind| labels::mind(work, mind);
    let effort = |mind: &Mind| label(mind).effort.unwrap_or_else(|| NO_EFFORT.to_string());
    Fleet {
        agents: table.by(
            |worked| Some(worked.session.agent.clone()),
            |agent| (agent_name(work, agent), None),
        ),
        efforts: table.by(
            |worked| Some(effort(&worked.mind)),
            |effort| (effort.clone(), None),
        ),
        models: table.by(
            |worked| Some((label(&worked.mind).model, label(&worked.mind).colour)),
            |(name, colour)| (name.clone(), Some(colour.clone())),
        ),
        minds: minds(span, &table),
        products: table.by(
            |worked| Some(labels::product(&worked.place)),
            |product| (product.clone(), None),
        ),
        branches: branches(&table),
        sessions: sorties(span),
    }
}

/// The agent's name on the pages.
pub(super) fn agent_name(work: &Work<'_>, agent: &str) -> String {
    let adapters = work.params.adapters.iter();
    let mut named = adapters
        .filter(|adapter| adapter.agent == agent)
        .map(|a| a.name.clone());
    named.next().unwrap_or_else(|| agent.to_string())
}

/// A range that is grouped many ways.
struct Table<'s, 'w, 'a> {
    span: &'s Span<'w, 'a>,
    /// Tokens written in all of it.
    written: u64,
}

impl<'s, 'w, 'a> Table<'s, 'w, 'a> {
    fn of(span: &'s Span<'w, 'a>) -> Self {
        let tokens = span
            .replies
            .iter()
            .map(|(_, worked)| worked.reply.piece.tokens);
        Self {
            span,
            written: tokens.map(|tokens| tokens.written).sum(),
        }
    }

    fn rows<K: Eq + Hash + Ord>(
        &self,
        key: impl Fn(&Worked<'a>) -> Option<K>,
        name: impl Fn(&K) -> (String, Option<String>),
    ) -> Vec<(K, Group)> {
        let mut groups: Vec<(K, Tally<'a>)> = groups(self.span, key).into_iter().collect();
        groups.sort_by(|(a, more), (b, less)| {
            let by_tokens = less.sum.written.cmp(&more.sum.written);
            by_tokens.then_with(|| a.cmp(b))
        });
        let row = |(key, tally): (K, Tally<'a>)| {
            let row = Group::of(self.span.work, name(&key), &tally, self.written);
            (key, row)
        };
        groups.into_iter().map(row).collect()
    }

    /// The groups by `key`, the most tokens first.
    fn by<K: Eq + Hash + Ord>(
        &self,
        key: impl Fn(&Worked<'a>) -> Option<K>,
        name: impl Fn(&K) -> (String, Option<String>),
    ) -> Vec<Group> {
        self.rows(key, name)
            .into_iter()
            .map(|(_, row)| row)
            .collect()
    }
}

/// What the operator broke in on since `from`: the last reply before it, and
/// how often.
pub(super) fn broken_in_on<'w, 'a>(
    work: &'w Work<'a>,
    from: DateTime<Utc>,
) -> Vec<(&'w Worked<'a>, u64)> {
    let mut all = Vec::new();
    for seen in &work.sessions {
        let own = work.replies_of(seen);
        for (at, mark, n) in seen.facts.marks.since(from) {
            let before = own
                .partition_point(|worked| worked.at() <= at)
                .checked_sub(1);
            let last = before.and_then(|place| own.get(place));
            if let (Mark::SteppedIn, Some(last)) = (mark, last) {
                all.push((last, n));
            }
        }
    }
    all
}

fn minds(span: &Span<'_, '_>, table: &Table<'_, '_, '_>) -> Vec<Asked> {
    let mut stepped_in: HashMap<&Mind, u64> = HashMap::new();
    for (last, n) in broken_in_on(span.work, span.from) {
        *stepped_in.entry(&last.mind).or_default() += n;
    }
    let rows = table.rows(
        |worked| Some(worked.mind.clone()),
        |mind| {
            let label = labels::mind(span.work, mind);
            (label.whole(), Some(label.colour))
        },
    );
    let row = |(mind, group): (Mind, Group)| Asked {
        group,
        stepped_in: Num(stepped_in.get(&mind).copied().unwrap_or(0)),
    };
    rows.into_iter().map(row).collect()
}

/// The branches of products, the worst score first and those without one last.
fn branches(table: &Table<'_, '_, '_>) -> Vec<Group> {
    let key = |worked: &Worked<'_>| -> Option<(Text, Option<Text>)> {
        let product = worked.place.product.clone()?;
        Some((product, worked.reply.piece.branch.clone()))
    };
    let mut branches = table.by(key, |(product, branch)| {
        let name = branch
            .as_deref()
            .map_or_else(|| format!("{product}, {NO_BRANCH}"), str::to_string);
        (name, None)
    });
    let score = |group: &Group| group.score.unwrap_or(f64::INFINITY);
    branches.sort_by(|a, b| score(a).total_cmp(&score(b)));
    branches.truncate(table.span.work.params.lists.long);
    branches
}

fn sorties(span: &Span<'_, '_>) -> Vec<Sortie> {
    let mut times: HashMap<&SessionName, (DateTime<Utc>, DateTime<Utc>, u64)> = HashMap::new();
    for (at, seen, n) in span.messages() {
        let (first, last, messages) = times.entry(seen.name).or_insert((at, at, 0));
        (*first, *last) = ((*first).min(at), (*last).max(at));
        *messages += n;
    }
    let own = groups(span, |worked| Some(worked.session.clone()));
    let sessions = span.work.sessions.iter();
    let sortie = |seen: &crate::work::Seen<'_>| {
        let (first, last, messages) = *times.get(seen.name)?;
        let nothing = Tally::default();
        let tally = own.get(seen.name).unwrap_or(&nothing);
        Some(Sortie {
            who: who(span.work, seen),
            began: span.work.zone.wall(first).format("%H:%M").to_string(),
            secs: (last - first).as_seconds_f64(),
            messages: Num(messages),
            added: Num(tally.added),
            written: span.work.amount(tally.sum.written_both()),
        })
    };
    let mut sorties: Vec<Sortie> = sessions.filter_map(sortie).collect();
    sorties.sort_by_key(|sortie| std::cmp::Reverse(sortie.messages));
    sorties.truncate(span.work.params.lists.long);
    sorties
}
