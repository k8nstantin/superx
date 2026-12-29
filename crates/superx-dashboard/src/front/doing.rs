//! What a session does now, by the strongest call of its newest reply that has
//! any, whatever their order. Written on 2026-12-28 from `claim_doing` of
//! `crates/superx-mod-ui/src/stats.rs` at 4dbd49c9.

use serde::Serialize;
use ts_rs::TS;

use crate::change::{of_the_work, shell, writes};
use crate::tools::Does;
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
