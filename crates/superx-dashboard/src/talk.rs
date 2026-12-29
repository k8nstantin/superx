//! The answer of a page of a conversation: which lines, and what each shows.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use superx_jeffe::value::Uuid;
use superx_jeffe::{LineText, Reader};
use ts_rs::TS;

use crate::facts::{SessionName, Text};
use crate::held::Held;
use crate::labels;
use crate::places::{cut, Most, Place, Start, Wish};
use crate::say::{Amount, Clock};
use crate::shown::{self, taken, Part, Taken};
use crate::states::State;
use crate::sums::Sum;
use crate::who::{Who, Whos};
use crate::work::{Work, Worked};

/// How much of a conversation is sent at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Talking {
    /// The most lines of one answer.
    pub lines: usize,
    /// A text longer than this is folded.
    pub fold_chars: usize,
    /// The most bars of the strip: with more replies, neighbours share one.
    pub strip_bars: usize,
    /// How many lines of a call's input and of what it gave an export keeps
    /// when it is asked for the first ones.
    pub tool_lines: usize,
}

impl Talking {
    /// Whether it can be: the kernel's reader gives 500 rows at once.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let others = [self.fold_chars, self.strip_bars, self.tool_lines];
        (1..=500).contains(&self.lines) && others.iter().all(|most| *most >= 1)
    }
}

/// A page of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Talk {
    /// Its lines, in their order.
    pub lines: Vec<TalkLine>,
    /// The place of the first of them, from 0.
    #[ts(type = "number")]
    pub first: u64,
    /// How many lines there are in all, of those asked for.
    #[ts(type = "number")]
    pub of: u64,
    /// Lines came in before those the page holds: it begins anew with these.
    pub is_afresh: bool,
    /// What the session's lines are, for the marks that show one alone.
    pub present: Vec<Who>,
    /// Said when the session began before what is held.
    pub begins: Option<String>,
    /// How far the first read is, of 1, while it goes on: there are more lines
    /// than these.
    pub first_read: Option<f64>,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct TalkLine {
    /// The id of its row.
    pub row: String,
    /// Its place, from 0.
    #[ts(type = "number")]
    pub n: u64,
    /// When it was written, in milliseconds since 1970.
    #[ts(type = "number | null")]
    pub at: Option<i64>,
    /// The same on the clock on the wall: `14:05:09`.
    pub time: Option<String>,
    /// Its day: `28 December`.
    pub day: Option<String>,
    /// The colour of the model, of a line of a reply.
    pub colour: Option<String>,
    /// Whether a helper agent wrote it.
    pub is_helper: bool,
    /// What stands at the first line of a reply.
    pub head: Option<ReplyHead>,
    /// Its parts, in their order.
    pub parts: Vec<Part>,
}

/// Who wrote a reply, and how much.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct ReplyHead {
    /// The model.
    pub model: String,
    /// The effort asked of it.
    pub effort: Option<String>,
    /// The model's colour.
    pub colour: String,
    /// Tokens written.
    pub written: Amount,
}

/// Which lines are shown, before their texts are there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// Whose they are.
    pub session: SessionName,
    /// Where they are.
    pub places: Vec<Place>,
    /// The place of the first.
    pub first: usize,
    /// How many there are in all.
    pub of: usize,
    /// Whether the page begins anew.
    pub is_afresh: bool,
    /// What the session's lines are.
    pub present: Whos,
}

/// Why nothing is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotThere {
    /// The session.
    Session,
    /// The row, in it.
    Row,
}

/// The lines `from` names, at most `most_rows`, which is what one question
/// for their texts can be for. From what is held, without a call.
///
/// # Errors
///
/// The session is not held, or not the row it names.
pub fn choose(
    held: &Held,
    session: &SessionName,
    wish: Wish,
    from: Start,
    most_rows: usize,
) -> Result<Chosen, NotThere> {
    let resolved = held.params();
    let most = Most {
        lines: resolved.params.talk.lines.min(most_rows),
        chars: resolved.params.batch_chars,
    };
    let all = Wish {
        only: Whos::default(),
        ..wish
    };
    let places = held.places().of(session, all).ok_or(NotThere::Session)?;
    let mut present = Whos::default();
    places.iter().for_each(|place| present.join(place.whos));
    let mut places = places;
    places.retain(|place| wish.takes(place));
    let cut = cut(&places, from, most).ok_or(NotThere::Row)?;
    let of = places.len();
    let first = cut.lines.start;
    Ok(Chosen {
        session: session.clone(),
        places: places.get(cut.lines).unwrap_or(&[]).to_vec(),
        first,
        of,
        is_afresh: cut.is_afresh,
        present,
    })
}

/// The page of `chosen`, whose texts are `texts`. Computation, for a thread
/// that may be kept busy.
#[must_use]
pub fn talk(held: &Held, clock: Clock, chosen: &Chosen, texts: &HashMap<Uuid, LineText>) -> Talk {
    let resolved = held.params();
    let params = &resolved.params;
    let fold = Some(params.talk.fold_chars);
    let agent = &*chosen.session.agent;
    let of_place = |place: &Place| {
        let line = texts.get(&place.id);
        let from = shown::Source {
            agent,
            kind: line.and_then(|line| line.kind.as_deref()),
            is_talk: place.is_talk,
        };
        let text = line.and_then(|line| line.text.as_deref());
        let taken = taken(text, from, &params.refusals, fold);
        (*place, taken)
    };
    let all: Vec<(Place, Taken)> = chosen.places.iter().map(of_place).collect();
    let going = held.going();
    let facts = held.facts();
    let outside = held.outside();
    let work = Work::at((clock.now, clock.zone), &facts, &outside, params);
    Talk {
        lines: lines(&work, chosen, all),
        first: crate::len64(chosen.first),
        of: crate::len64(chosen.of),
        is_afresh: chosen.is_afresh,
        present: chosen.present.each().collect(),
        begins: begins(&work, &chosen.session),
        first_read: going.first_read,
    }
}

/// Whether the session began before the window: `Begins before 28 November:
/// the lines before are not held.`
pub(crate) fn begins(work: &Work<'_>, session: &SessionName) -> Option<String> {
    let mut sessions = work.sessions.iter();
    let seen = sessions.find(|seen| seen.name == session)?;
    // The entity's id was made when the session was first seen.
    let is_older = seen.facts.entity? < Reader::first_id_at(work.from);
    let day = work.zone.day(work.from).format("%-d %B");
    is_older.then(|| format!("Begins before {day}: the lines before are not held."))
}

/// The id a line's reply is held under.
fn reply_of(session: &SessionName, place: &Place, taken: &Taken) -> Option<Text> {
    let numbered = || Some(format!("{session}:{}", place.step?).into());
    taken.reply.clone().or_else(numbered)
}

fn lines(work: &Work<'_>, chosen: &Chosen, all: Vec<(Place, Taken)>) -> Vec<TalkLine> {
    let ids: Vec<Option<Text>> = all
        .iter()
        .map(|(place, taken)| reply_of(&chosen.session, place, taken))
        .collect();
    let wanted: HashSet<&Text> = ids.iter().flatten().collect();
    // Among those of every session: a session that went on from another holds
    // replies that are the other's.
    let replies = work.replies.iter();
    let replies: HashMap<&Text, &Worked<'_>> = replies
        .map(|worked| (&worked.reply.piece.id, worked))
        .filter(|(id, _)| wanted.contains(id))
        .collect();
    let mut before: Option<&Text> = None;
    let mut lines = Vec::with_capacity(all.len());
    for (nth, ((place, taken), id)) in all.into_iter().zip(&ids).enumerate() {
        let worked = id.as_ref().and_then(|id| replies.get(id));
        let is_first = worked.is_some_and(|worked| place.at == Some(worked.at()));
        let is_first = is_first && before != id.as_ref();
        before = id.as_ref();
        let wall = place.at.map(|at| work.zone.wall(at));
        let said = |form: &str| wall.map(|wall| wall.format(form).to_string());
        let head = worked.map(|worked| head(work, worked));
        lines.push(TalkLine {
            row: place.id.to_string(),
            n: crate::len64(chosen.first.saturating_add(nth)),
            at: place.at.map(|at: DateTime<Utc>| at.timestamp_millis()),
            time: said("%H:%M:%S"),
            day: said("%-d %B"),
            colour: head.as_ref().map(|head| head.colour.clone()),
            is_helper: taken.is_helper,
            head: head.filter(|_| is_first),
            parts: taken.parts,
        });
    }
    lines
}

fn head(work: &Work<'_>, worked: &Worked<'_>) -> ReplyHead {
    let mind = labels::mind(work, &worked.mind);
    ReplyHead {
        model: mind.model,
        effort: mind.effort,
        colour: mind.colour,
        written: work.amount(Sum::of([worked]).written_both()),
    }
}

/// Whether a session can still get lines.
#[must_use]
pub fn goes_on(state: State) -> bool {
    state != State::Ended
}

/// The address of a session's conversation, at its newest line.
#[must_use]
pub fn address(session: &SessionName) -> String {
    format!("/session/{session}/talk")
}

#[cfg(test)]
#[path = "tests/talk.rs"]
mod tests;
