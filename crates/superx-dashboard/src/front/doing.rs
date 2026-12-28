//! What a session does now, by the strongest call of its newest reply that has
//! any, whatever their order. Written on 2026-12-28 from `claim_doing` of
//! `crates/superx-mod-ui/src/stats.rs` at 4dbd49c9.

use serde::Serialize;
use ts_rs::TS;

use crate::did::{Shell, Written};
use crate::today::boxes::refused_by;
use crate::tools::{is_work, Does};
use crate::work::{Called, Work, Worked};

/// What a session does, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// Nothing.
    Quiet,
    /// It thinks.
    Thinking,
    /// It uses a tool that is none of the others.
    Working,
    /// It reads.
    Reading,
    /// It writes files of the work.
    Writing,
    /// It tests or builds.
    Verifying,
}

/// What the session of `replies` does, in the order they began.
#[must_use]
pub fn doing(work: &Work<'_>, replies: &[&Worked<'_>]) -> Doing {
    let mut newest_first = replies.iter().rev();
    let calls = newest_first.find(|worked| !worked.calls.is_empty());
    let calls = calls.map_or(&[][..], |worked| &worked.calls);
    let strongest = calls.iter().map(|called| of_a_call(work, called)).max();
    let thinks = |worked: &&Worked<'_>| {
        let piece = &worked.reply.piece;
        piece.tokens.thinking.unwrap_or(0) > 0 || piece.wrote.thought == Some(true)
    };
    strongest.unwrap_or_else(|| match replies.iter().any(thinks) {
        true => Doing::Thinking,
        false => Doing::Quiet,
    })
}

fn of_a_call(work: &Work<'_>, called: &Called<'_>) -> Doing {
    let asked = called.asked;
    match work.params.tools.does(&asked.tool) {
        Does::Write if writes(work, called).is_some() => Doing::Writing,
        Does::Read => Doing::Reading,
        Does::Shell => match shell(work, called) {
            Some(shell) if shell.verifies => Doing::Verifying,
            Some(shell) if of_the_work(work, shell).is_some() => Doing::Writing,
            Some(shell) if shell.writes.is_none() && shell.only_looks => Doing::Reading,
            Some(_) | None => Doing::Working,
        },
        Does::Write | Does::Other => Doing::Working,
    }
}

/// The file of the work a call of a writing tool writes; none when it is no
/// file of the work, and when the call failed.
pub(super) fn writes<'a>(work: &Work<'_>, called: &Called<'a>) -> Option<&'a str> {
    let failed = called.done.is_some_and(|done| done.error.is_some());
    let file = called.asked.file.as_deref();
    file.filter(|file| !failed && is_work(file, work))
}

/// What the command of a call does; none when it was refused, and so did not
/// run.
pub(super) fn shell<'a>(work: &Work<'_>, called: &Called<'a>) -> Option<&'a Shell> {
    let refused = |done| refused_by(done, work.params).is_some();
    let shell = called.asked.did.shell.as_deref();
    shell.filter(|_| !called.done.is_some_and(refused))
}

/// What a command writes of the work: the files, or something it does not
/// name; none when it writes nothing of it.
pub(super) fn of_the_work<'a>(work: &Work<'_>, shell: &'a Shell) -> Option<Vec<&'a Written>> {
    let is_of_it = |written: &&Written| {
        let file = written.file.as_deref();
        file.is_none_or(|file| is_work(file, work))
    };
    let written: Vec<&Written> = shell.writes.iter().flatten().filter(is_of_it).collect();
    (!written.is_empty()).then_some(written)
}
