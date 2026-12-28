//! Where every captured row of a session is, without its text: what a page of
//! its conversation, a search and an export are chosen from.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Utc};
use superx_jeffe::value::Uuid;
use superx_jeffe::{Lines, Reader};

use crate::facts::SessionName;
use crate::who::Whos;

/// One row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Its id.
    pub id: Uuid,
    /// The table it is in.
    pub lines: Lines,
    /// The line's own time, when it says one.
    pub at: Option<DateTime<Utc>>,
    /// The line's own number in its session, for an agent that numbers them.
    pub step: Option<i64>,
    /// How many characters its text has.
    pub chars: u64,
    /// What it is.
    pub whos: Whos,
    /// Whether it is of the conversation; else it is shown with everything
    /// alone.
    pub is_talk: bool,
}

/// Which rows of a session are asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wish {
    /// Every row, not the conversation alone.
    pub is_everything: bool,
    /// Only rows that are one of these; with none, all.
    pub only: Whos,
}

impl Wish {
    /// Whether it asks for this row.
    #[must_use]
    pub fn takes(self, place: &Place) -> bool {
        (self.is_everything || place.is_talk)
            && (self.only.is_empty() || self.only.meets(place.whos))
    }
}

/// The places of every session.
#[derive(Debug, Clone, Default)]
pub struct Places(HashMap<SessionName, Vec<Place>>);

impl Places {
    /// Puts one in.
    pub fn put(&mut self, session: &SessionName, place: Place) {
        match self.0.get_mut(session) {
            Some(places) => places.push(place),
            None => {
                self.0.insert(session.clone(), vec![place]);
            }
        }
    }

    /// Lets go of every row made before `from`.
    pub fn forget(&mut self, from: DateTime<Utc>) {
        let first = Reader::first_id_at(from);
        self.0.retain(|_, places| {
            places.retain(|place| place.id > first);
            !places.is_empty()
        });
    }

    /// Those of a session that `wish` takes, in the order of its
    /// conversation; none for a session that is not there.
    #[must_use]
    pub fn of(&self, session: &SessionName, wish: Wish) -> Option<Vec<Place>> {
        let mut places = in_order(self.0.get(session)?);
        places.retain(|place| wish.takes(place));
        Some(places)
    }

    /// The session's row of this id, and whose it is.
    #[must_use]
    pub fn find(&self, id: Uuid) -> Option<(&SessionName, Place)> {
        self.0.iter().find_map(|(session, places)| {
            let place = places.iter().find(|place| place.id == id)?;
            Some((session, *place))
        })
    }
}

/// By the line's own number, or its own time; lines of the same by their row.
/// A line that says neither stands after the row before it.
fn in_order(places: &[Place]) -> Vec<Place> {
    let mut by_row = places.to_vec();
    by_row.sort_unstable_by_key(|place| place.id);
    let mut last = i64::MIN;
    let mut keyed: Vec<(i64, Place)> = Vec::with_capacity(by_row.len());
    for place in by_row {
        let own = place.at.map(|at| at.timestamp_micros());
        last = place.step.or(own).unwrap_or(last);
        keyed.push((last, place));
    }
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, place)| place).collect()
}

/// Which stretch of a conversation is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The newest lines.
    End,
    /// The lines from this place on.
    At(usize),
    /// The lines right before this place.
    Before(usize),
    /// The lines from this row on.
    Row(Uuid),
    /// The lines from this moment on.
    Time(DateTime<Utc>),
    /// What came after this row, which stood at this place.
    After(Uuid, usize),
}

/// How much one answer holds at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Most {
    /// So many lines.
    pub lines: usize,
    /// So many characters, but for one longer line alone.
    pub chars: u64,
}

/// A stretch of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    /// Its lines, by their places.
    pub lines: Range<usize>,
    /// It does not go on from what the page holds: lines came in before the
    /// last one it has, and it begins anew.
    pub is_afresh: bool,
}

/// The stretch `from` names, of `places`; none when it names a row that is
/// not among them.
#[must_use]
pub fn cut(places: &[Place], from: Start, most: Most) -> Option<Cut> {
    let on = |lines| Cut {
        lines,
        is_afresh: false,
    };
    let position = |id: Uuid| places.iter().position(|place| place.id == id);
    Some(match from {
        Start::End => on(back(places, places.len(), most)),
        Start::Before(end) => on(back(places, end.min(places.len()), most)),
        Start::At(start) => on(ahead(places, start.min(places.len()), most)),
        Start::Row(id) => on(ahead(places, position(id)?, most)),
        Start::Time(time) => {
            let is_late = |place: &Place| place.at.is_some_and(|at| at >= time);
            let start = places.iter().position(is_late).unwrap_or(places.len());
            // Past the last line there is nothing: the newest are shown.
            match start == places.len() {
                true => on(back(places, start, most)),
                false => on(ahead(places, start, most)),
            }
        }
        Start::After(id, stood) if position(id) == Some(stood) => {
            on(ahead(places, stood.saturating_add(1), most))
        }
        Start::After(..) => Cut {
            lines: back(places, places.len(), most),
            is_afresh: true,
        },
    })
}

/// As many lines from `start` on as an answer holds.
pub(crate) fn ahead(places: &[Place], start: usize, most: Most) -> Range<usize> {
    let rest = places.get(start..).unwrap_or(&[]);
    start..start.saturating_add(fit(rest.iter(), most))
}

/// As many lines before `end` as an answer holds.
pub(crate) fn back(places: &[Place], end: usize, most: Most) -> Range<usize> {
    let rest = places.get(..end).unwrap_or(&[]);
    end.saturating_sub(fit(rest.iter().rev(), most))..end
}

/// How many of `places` fit into one answer: one at least, when there is one.
fn fit<'p>(places: impl Iterator<Item = &'p Place>, most: Most) -> usize {
    let mut chars = 0_u64;
    let mut held = 0_usize;
    for place in places.take(most.lines) {
        chars = chars.saturating_add(place.chars);
        if chars > most.chars && held > 0 {
            break;
        }
        held += 1;
    }
    held
}

#[cfg(test)]
#[path = "tests/places.rs"]
mod tests;
