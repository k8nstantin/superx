//! The section Deviations: what went another way than it should have.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use ts_rs::TS;

use crate::did::Ship;
use crate::facts::{SessionName, Text};
use crate::labels;
use crate::work::{Seen, Work};

use super::steps::{Span, Step};
use super::texts::copies;
use super::{who, Num, Who};

/// The section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Deviations {
    /// Pull requests opened after every gate had passed since the last change.
    pub gated: Num,
    /// Those that were not.
    pub ungated: Num,
    /// Changes of files the operator wants to see.
    pub guarded: Num,
    /// The same text in several files: their names, the most first.
    pub copies: Vec<Vec<String>>,
    /// Between the operator's turns, how far each session spread.
    pub focus: Vec<Focus>,
    /// Sessions that run or are paused and circle.
    pub circling: Num,
}

/// How far a session spread between two turns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Focus {
    /// The session.
    pub who: Who,
    /// Its model.
    pub model: String,
    /// Its colour.
    pub colour: String,
    /// Between how many pairs of turns it changed files.
    pub windows: Num,
    /// In how many folders at once, the middle one.
    pub middle: Num,
    /// The most.
    pub most: Num,
    /// The branches it worked on.
    pub branches: Num,
}

/// The section of `span`.
#[must_use]
pub fn deviations(span: &Span<'_, '_>) -> Deviations {
    let (gated, ungated) = gates(span);
    let guards = &span.work.params.guarded;
    let files = span.steps.iter().filter_map(|step| step.change.as_ref());
    let files = files.flat_map(|change| &change.files);
    let guarded = files.filter(|file| guards.iter().any(|guard| guard.has(file)));
    let copies = copies(&span.steps).into_iter();
    let names = |files: BTreeSet<&str>| files.into_iter().map(str::to_string).collect();
    Deviations {
        gated: Num(gated),
        ungated: Num(ungated),
        guarded: Num(crate::len64(guarded.count())),
        copies: copies
            .take(span.work.params.lists.short)
            .map(names)
            .collect(),
        focus: focus(span),
        circling: Num(circling(span)),
    }
}

/// What one session did since its last change.
#[derive(Default)]
struct Checked<'p> {
    changed: bool,
    passed: BTreeSet<&'p str>,
}

/// Pull requests opened with and without every gate passed; one opened by a
/// session that changed nothing is neither.
fn gates(span: &Span<'_, '_>) -> (u64, u64) {
    let gates = &span.work.params.signs.gates;
    let mut sessions: HashMap<&SessionName, Checked<'_>> = HashMap::new();
    let (mut gated, mut ungated) = (0, 0);
    for step in &span.steps {
        let checked = sessions.entry(step.seen.name).or_default();
        if step.change.is_some() {
            checked.changed = true;
            checked.passed.clear();
        }
        for gate in gates.iter().filter(|gate| passed(step, &gate.name)) {
            let asked = step.called.asked;
            let shell = asked.did.shell.as_deref().zip(asked.command.as_deref());
            if shell.is_some_and(|(shell, command)| gate.is_run_by(shell, command)) {
                checked.passed.insert(&gate.name);
            }
        }
        let opened = step
            .shipped()
            .into_iter()
            .filter(|ship| *ship == Ship::Opened);
        let opened = crate::len64(opened.count());
        if checked.changed {
            let is_gated = checked.passed.len() == gates.len();
            *(if is_gated { &mut gated } else { &mut ungated }) += opened;
        }
    }
    (gated, ungated)
}

fn passed(step: &Step<'_, '_>, gate: &str) -> bool {
    let done = step.called.done;
    done.is_some_and(|done| done.heard.gates.iter().any(|passed| **passed == *gate))
}

/// The sessions that spread the widest, the widest first.
fn focus(span: &Span<'_, '_>) -> Vec<Focus> {
    let mut windows: HashMap<&SessionName, BTreeMap<usize, BTreeSet<&str>>> = HashMap::new();
    for step in &span.steps {
        let Some(change) = &step.change else { continue };
        let turns = step.seen.facts.turns.iter();
        let window = turns.take_while(|(turn, _)| *turn <= step.at()).count();
        let folders = change
            .files
            .iter()
            .filter_map(|file| Some(file.rsplit_once('/')?.0));
        let of_session = windows.entry(step.seen.name).or_default();
        of_session.entry(window).or_default().extend(folders);
    }
    let sessions = span.work.sessions.iter();
    let of = |seen: &Seen<'_>| spread(span, seen, windows.get(seen.name)?);
    let mut focus: Vec<Focus> = sessions.filter_map(of).collect();
    focus.sort_by_key(|focus| std::cmp::Reverse((focus.most, focus.middle)));
    focus.truncate(span.work.params.lists.long);
    focus
}

fn spread(
    span: &Span<'_, '_>,
    seen: &Seen<'_>,
    windows: &BTreeMap<usize, BTreeSet<&str>>,
) -> Option<Focus> {
    let mut counts: Vec<u64> = windows.values().map(|w| crate::len64(w.len())).collect();
    counts.sort_unstable();
    let last = span.work.last_own(seen)?;
    let label = labels::mind(span.work, &last.mind);
    let own = span.replies.iter().filter(|(of, _)| of.name == seen.name);
    let branches: BTreeSet<&Text> = own
        .filter_map(|(_, worked)| worked.reply.piece.branch.as_ref())
        .collect();
    Some(Focus {
        who: who(span.work, seen),
        model: label.model,
        colour: label.colour,
        windows: Num(crate::len64(counts.len())),
        middle: Num(counts.get(counts.len() / 2).copied()?),
        most: Num(counts.last().copied()?),
        branches: Num(crate::len64(branches.len())),
    })
}

/// How many sessions that are not over write the same things again and again.
fn circling(span: &Span<'_, '_>) -> u64 {
    let open = |seen: &&Seen<'_>| seen.state != crate::states::State::Ended;
    let sessions = span.work.sessions.iter().filter(open);
    crate::len64(
        sessions
            .filter(|seen| circles(span.work, seen, span))
            .count(),
    )
}

fn circles(work: &Work<'_>, seen: &Seen<'_>, span: &Span<'_, '_>) -> bool {
    let own = work.replies_of(seen).iter();
    let replies: Vec<_> = own.filter(|worked| worked.at() >= span.from).collect();
    let changed = crate::front::changed::Changed::of(work, seen.facts, &replies);
    let bands = work.params.bands;
    let own = changed.own_share().unwrap_or(0.0) * 100.0;
    let back = changed.came_back_to(work.params.spans.revisit_at);
    own >= bands.self_churn_bad && back >= bands.revisited_bad
}
