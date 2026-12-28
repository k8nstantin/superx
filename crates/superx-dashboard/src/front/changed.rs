//! What a session changed: the lines, the files, and how much of what it wrote
//! again nobody asked for. Written on 2026-12-28 from the live rows of
//! `crates/superx-mod-ui/src/stats.rs` at 4dbd49c9.

use std::collections::HashMap;

use chrono::TimeDelta;

use crate::change::{looks_at, shell, Change};
use crate::facts::Session;
use crate::sums::share;
use crate::work::{Called, Work, Worked};

/// What was asked for, and what the agent did of itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Split {
    asked: u64,
    own: u64,
}

impl Split {
    fn add(&mut self, is_asked: bool, n: u64) {
        let part = if is_asked {
            &mut self.asked
        } else {
            &mut self.own
        };
        *part = part.saturating_add(n);
    }

    /// The agent's own share, of 1; none of nothing.
    fn own_share(self) -> Option<f64> {
        share(self.own as f64, self.asked.saturating_add(self.own) as f64)
    }
}

/// What a session changed.
#[derive(Debug, Default)]
pub struct Changed<'a> {
    /// Lines put in.
    pub added: u64,
    /// Lines taken out, where that is known.
    pub replaced: u64,
    /// The files it wrote and those it looked at, the newest first.
    pub files: Vec<&'a str>,
    /// How often it wrote each file.
    times: HashMap<&'a str, u64>,
    /// Lines written again.
    lines: Split,
    /// Edits that changed a file where it lies: of some, how many lines they
    /// took out is not known.
    edits: Split,
}

impl<'a> Changed<'a> {
    /// What the replies of a session changed, in the order they began.
    #[must_use]
    pub fn of(work: &Work<'_>, session: &Session, replies: &[&Worked<'a>]) -> Self {
        let spans = work.params.spans;
        let is_asked = |at| session.is_steered(at, spans.steering_secs);
        let mut changed = Self::default();
        for called in replies.iter().rev().flat_map(|w| w.calls.iter().rev()) {
            changed.add(work, called, is_asked(called.asked.at));
        }
        changed.files.truncate(spans.files_now);
        changed
    }

    fn add(&mut self, work: &Work<'_>, called: &Called<'a>, is_asked: bool) {
        let Some(change) = Change::of(work, called) else {
            for file in looks_at(work, called) {
                self.name(Some(file));
            }
            return;
        };
        self.added = self.added.saturating_add(change.added);
        self.replaced = self.replaced.saturating_add(change.replaced);
        self.lines.add(is_asked, change.replaced);
        self.edits.add(is_asked, u64::from(change.is_rewrite));
        for file in change.files {
            self.write(file);
        }
    }

    fn write(&mut self, file: &'a str) {
        *self.times.entry(file).or_default() += 1;
        self.name(Some(file));
    }

    fn name(&mut self, file: Option<&'a str>) {
        let new = file.filter(|file| !self.files.contains(file));
        self.files.extend(new);
    }

    /// The share, of 1, of what it wrote again that nobody asked for: in lines,
    /// or in edits when no line is known to be taken out.
    #[must_use]
    pub fn own_share(&self) -> Option<f64> {
        self.lines.own_share().or_else(|| self.edits.own_share())
    }

    /// How many files it wrote `times` times or more.
    #[must_use]
    pub fn came_back_to(&self, times: u64) -> u64 {
        crate::len64(self.times.values().filter(|n| **n >= times).count())
    }
}

/// The newest thing a session shipped, in words, and how long before `now`.
#[must_use]
pub fn shipped(work: &Work<'_>, replies: &[&Worked<'_>]) -> Option<(String, TimeDelta)> {
    let calls = replies.iter().rev().flat_map(|w| w.calls.iter().rev());
    let of = |called: &Called<'_>| {
        // Until its answer is there, nothing is known to have happened.
        let done = called.done?;
        let shell = shell(work, called)?;
        let failed = done.error.is_some();
        let shipped = crate::did::shipped::each(shell, done.printed.as_deref(), failed);
        let (_, said) = shipped.into_iter().next_back()?;
        Some((said, work.now - done.at))
    };
    calls.filter_map(of).next()
}
