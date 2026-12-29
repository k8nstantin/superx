//! How sessions fill their context: the four of the last day that stored the
//! most, a bar for each reply.

use serde::Serialize;
use ts_rs::TS;

use crate::board::{CONTEXTS, LAST_DAY};
use crate::labels;
use crate::marks::Mark;
use crate::say::{many, Twice};
use crate::sums::Sum;
use crate::today::{legend, Kind, Page, Part};
use crate::work::{Seen, Worked};

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Contexts {
    /// The sessions, the most stored first.
    pub sessions: Vec<Filled>,
    /// The models that are in it.
    pub legend: Vec<Kind>,
}

/// One session.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Filled {
    /// What it is of.
    pub name: String,
    /// How often it was emptied.
    pub emptied: String,
    /// What it stored.
    pub stored: Twice,
    /// The context each reply read, in their order.
    pub replies: Vec<Part>,
}

/// The replies of a session's own agent in the last day.
pub(super) fn new_replies<'w, 'a>(page: &Page<'w, 'a>, seen: &Seen<'_>) -> Vec<&'w Worked<'a>> {
    let since = page.work.now - LAST_DAY;
    let own = page.work.replies_of(seen).iter();
    own.filter(|worked| worked.at() >= since && worked.reply.piece.helper.is_none())
        .collect()
}

/// How often a session's context was emptied in the last day.
pub(super) fn emptied(page: &Page<'_, '_>, seen: &Seen<'_>) -> u64 {
    let since = page.work.now - LAST_DAY;
    let is_emptied = |mark: &Mark| matches!(mark, Mark::Emptied(_));
    seen.facts.marks.count(since, is_emptied)
}

pub(super) fn contexts(page: &Page<'_, '_>) -> Contexts {
    let sessions = page.work.sessions.iter().map(|seen| {
        let replies = new_replies(page, seen);
        (seen, Sum::of(replies.iter().copied()), replies)
    });
    let mut sessions: Vec<_> = sessions.filter(|(_, sum, _)| sum.stored > 0).collect();
    sessions.sort_by_key(|(_, sum, _)| std::cmp::Reverse(sum.stored));
    let filled = |(seen, sum, replies): &(&Seen<'_>, Sum, Vec<&Worked<'_>>)| {
        let stored = page.work.amount(sum.stored_both());
        Filled {
            name: labels::session(page.work, page.tasks, seen),
            emptied: format!(
                "Emptied {} in {}",
                many(emptied(page, seen), "time", "times"),
                many(sum.replies, "reply", "replies")
            ),
            stored: page
                .work
                .twice(|size| format!("{} tokens stored", size.of(&stored))),
            replies: replies.iter().map(|worked| bar(page, worked)).collect(),
        }
    };
    Contexts {
        sessions: sessions.iter().take(CONTEXTS).map(filled).collect(),
        legend: legend(
            page,
            sessions
                .iter()
                .take(CONTEXTS)
                .flat_map(|(_, _, replies)| replies.iter().copied()),
        ),
    }
}

fn bar(page: &Page<'_, '_>, worked: &Worked<'_>) -> Part {
    let label = labels::mind(page.work, &worked.mind);
    let read = page.work.amount(Sum::of([worked]).read_both());
    let at = page.work.zone.wall(worked.at()).format("%H:%M");
    Part {
        n: read.n,
        hover: format!(
            "{at}, {}: {} tokens read{}",
            label.whole(),
            read.short,
            read.beside()
        ),
        colour: label.colour,
    }
}
