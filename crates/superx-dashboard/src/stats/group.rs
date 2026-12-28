//! What the replies and calls of one group come to: of a model, a product, a
//! branch, a session or a whole range.

use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

use serde::Serialize;
use ts_rs::TS;

use crate::bands::Score;
use crate::did::stages::{is_build, is_test};
use crate::facts::{SessionName, Tests, Text};
use crate::say::Amount;
use crate::sums::{share, Both, Sum};
use crate::work::{Work, Worked};

use super::steps::{End, Span, Step};
use super::{each, Num};

/// A group while it is counted.
#[derive(Debug, Default)]
pub struct Tally<'a> {
    /// Its replies.
    pub sum: Sum,
    /// Tokens sent new or put into the store.
    pub fresh: Both,
    /// Its calls that were answered.
    pub answered: u64,
    /// Those that failed.
    pub failed: u64,
    /// Those that were refused.
    pub refused: u64,
    /// Those without an answer yet.
    pub open: u64,
    /// Lines put in.
    pub added: u64,
    /// Lines taken out.
    pub removed: u64,
    /// Writes that do not say how many lines they took out.
    pub unsaid: u64,
    /// Lines taken out because the operator asked.
    pub asked_lines: u64,
    /// Lines taken out of the agent's own.
    pub own_lines: u64,
    /// Calls that changed something because the operator asked.
    pub asked_edits: u64,
    /// Those of the agent's own.
    pub own_edits: u64,
    /// Its tests.
    pub tests: Tests,
    /// Errors of compilers.
    pub compile_errors: u64,
    /// Calls that ran tests.
    pub test_runs: u64,
    /// Calls that built.
    pub builds: u64,
    /// Calls that put back what was taken out.
    pub undone: u64,
    /// How often each file was changed, and whether it was new.
    pub files: HashMap<&'a str, (u64, bool)>,
    /// Its sessions.
    pub sessions: BTreeSet<&'a SessionName>,
    /// Its products.
    pub products: BTreeSet<Text>,
}

impl<'a> Tally<'a> {
    /// Everything of a range.
    #[must_use]
    pub fn all(span: &Span<'_, 'a>) -> Self {
        let mut all = Self::default();
        for (_, worked) in &span.replies {
            all.reply(worked);
        }
        for step in &span.steps {
            all.step(step);
        }
        all
    }

    /// Adds a reply.
    pub fn reply(&mut self, worked: &Worked<'a>) {
        let tokens = &worked.reply.piece.tokens;
        self.sum.add(worked);
        let fresh = tokens.new.saturating_add(tokens.stored());
        self.fresh.add(fresh, worked.scale);
        self.sessions.insert(worked.session);
        self.products.extend(worked.place.product.clone());
    }

    /// Adds a call.
    pub fn step(&mut self, step: &Step<'_, 'a>) {
        let ended = match step.end {
            End::Answered => &mut self.answered,
            End::Failed => &mut self.failed,
            End::Refused => &mut self.refused,
            End::Open => &mut self.open,
        };
        *ended += 1;
        self.undone += u64::from(step.known.undoes);
        if let Some(tests) = step.tests {
            self.tests.passed = self.tests.passed.saturating_add(tests.passed);
            self.tests.failed = self.tests.failed.saturating_add(tests.failed);
        }
        if step.verifies() {
            let done = step.called.done;
            self.compile_errors += done.map_or(0, |done| done.heard.compile_errors);
        }
        self.test_runs += u64::from(step.labels().any(|label| is_test(label)));
        self.builds += u64::from(step.labels().any(|label| is_build(label)));
        self.change(step);
    }

    fn change(&mut self, step: &Step<'_, 'a>) {
        let Some(change) = &step.change else { return };
        self.added = self.added.saturating_add(change.added);
        self.removed = self.removed.saturating_add(change.replaced);
        self.unsaid += change.unsaid;
        let (lines, edits) = if step.is_asked {
            (&mut self.asked_lines, &mut self.asked_edits)
        } else {
            (&mut self.own_lines, &mut self.own_edits)
        };
        *lines = lines.saturating_add(change.replaced);
        *edits += 1;
        let said = step.called.done.is_some_and(|done| done.heard.is_new_file);
        let made = said || step.known.made;
        for file in &change.files {
            let (times, _) = self.files.entry(file).or_insert((0, made));
            *times += 1;
        }
    }

    /// The calls that ran and ended.
    #[must_use]
    pub fn ended(&self) -> u64 {
        self.answered.saturating_add(self.failed)
    }

    /// The share, of 1, of what it wrote again that nobody asked for: in
    /// lines, or in changes when no line is known to be taken out.
    #[must_use]
    pub fn unasked(&self) -> Option<f64> {
        let of = |own: u64, asked: u64| share(own as f64, own.saturating_add(asked) as f64);
        of(self.own_lines, self.asked_lines).or_else(|| of(self.own_edits, self.asked_edits))
    }

    /// Lines taken out of all lines changed.
    #[must_use]
    pub fn churn(&self) -> Option<f64> {
        let all = self.added.saturating_add(self.removed);
        share(self.removed as f64, all as f64)
    }

    /// Its score of 100: none of a group that changed and tested nothing.
    fn score(&self, weights: Score) -> Option<f64> {
        let tested = self.tests.passed.saturating_add(self.tests.failed);
        let asked = self.unasked().map(|own| 1.0 - own);
        let kept = share(self.removed as f64, self.added as f64).map(|gone| (1.0 - gone).max(0.0));
        Score::of([
            (weights.steering, asked),
            (weights.kept, kept),
            (
                weights.tests,
                share(self.tests.passed as f64, tested as f64),
            ),
            (
                weights.tools,
                share(self.answered as f64, self.ended() as f64),
            ),
        ])
    }
}

/// Groups by what they are of.
pub(super) fn groups<'a, K: Eq + Hash>(
    span: &Span<'_, 'a>,
    key: impl Fn(&Worked<'a>) -> Option<K>,
) -> HashMap<K, Tally<'a>> {
    let mut groups: HashMap<K, Tally<'a>> = HashMap::new();
    for (_, worked) in &span.replies {
        if let Some(key) = key(worked) {
            groups.entry(key).or_default().reply(worked);
        }
    }
    for step in &span.steps {
        if let Some(key) = key(step.worked) {
            groups.entry(key).or_default().step(step);
        }
    }
    groups
}

/// A group as the tables show it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Group {
    /// Its name.
    pub name: String,
    /// Its colour, when it is of a model.
    pub colour: Option<String>,
    /// Its replies.
    pub replies: Num,
    /// Its sessions.
    pub sessions: Num,
    /// Its products.
    pub products: Num,
    /// Tokens written.
    pub written: Amount,
    /// Of all tokens written in the range, its share of 1.
    pub share: Option<f64>,
    /// The thinking, of what it wrote; none when no line says it.
    pub thinking: Option<f64>,
    /// Tokens sent new or put into the store.
    pub fresh: Amount,
    /// Tokens written for a line put in.
    pub a_line: Option<Amount>,
    /// Lines put in.
    pub added: Num,
    /// Lines taken out.
    pub removed: Num,
    /// Lines taken out, of all lines changed.
    pub churn: Option<f64>,
    /// What it wrote again that nobody asked for, of 1.
    pub unasked: Option<f64>,
    /// Tests passed.
    pub passed: Num,
    /// Tests failed.
    pub failed_tests: Num,
    /// Calls that ran tests.
    pub test_runs: Num,
    /// Calls that failed.
    pub fails: Num,
    /// Calls that put back what was taken out.
    pub undone: Num,
    /// Files changed.
    pub files: Num,
    /// Of those, the new ones.
    pub new_files: Num,
    /// Its score of 100.
    pub score: Option<f64>,
}

impl Group {
    /// `tally` under a name, of a range in which `all` was written.
    #[must_use]
    pub fn of(
        work: &Work<'_>,
        (name, colour): (String, Option<String>),
        tally: &Tally<'_>,
        all: u64,
    ) -> Self {
        let written = tally.sum.written_both();
        let count = |n: usize| Num(crate::len64(n));
        let new_files = tally.files.values().filter(|(_, is_new)| *is_new).count();
        Self {
            name,
            colour,
            replies: Num(tally.sum.replies),
            sessions: count(tally.sessions.len()),
            products: count(tally.products.len()),
            written: work.amount(written),
            share: share(written.n as f64, all as f64),
            thinking: tally.sum.thinking_share(),
            fresh: work.amount(tally.fresh),
            a_line: each(work, written, tally.added),
            added: Num(tally.added),
            removed: Num(tally.removed),
            churn: tally.churn(),
            unasked: tally.unasked(),
            passed: Num(tally.tests.passed),
            failed_tests: Num(tally.tests.failed),
            test_runs: Num(tally.test_runs),
            fails: Num(tally.failed),
            undone: Num(tally.undone),
            files: count(tally.files.len()),
            new_files: count(new_files),
            score: tally.score(work.params.score),
        }
    }
}
