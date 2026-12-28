//! The search through one conversation: the lines that hold the words, in any
//! letter case, the newest first.
//!
//! Several words are looked for as they are typed, one after the other, as the
//! search of the dashboard of today looks for them. What is looked in is what
//! a line shows, so that a quotation mark is one here too, and not as a line
//! writes it.

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use superx_jeffe::value::Uuid;
use superx_jeffe::LineText;
use ts_rs::TS;

use crate::params::{Params, Refusal};
use crate::places::{back, Most, Place};
use crate::shown::{taken, Part, Source};
use crate::time::Zone;
use crate::who::Who;

/// The bounds of a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    /// The most lines of one answer.
    pub hits: usize,
    /// How long one question looks, in seconds.
    pub secs: u64,
    /// How much of a line is shown on each side of the words.
    pub around_chars: usize,
}

impl Finding {
    /// Whether it can be.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        (1..=500).contains(&self.hits) && self.secs >= 1 && self.around_chars >= 1
    }

    /// How long one question looks.
    #[must_use]
    pub fn limit(&self) -> Duration {
        Duration::from_secs(self.secs)
    }
}

/// The words that are looked for, in small letters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words(String);

impl Words {
    /// Those typed; none when nothing is.
    #[must_use]
    pub fn typed(words: &str) -> Option<Self> {
        let words = words.trim();
        (!words.is_empty()).then(|| Self(words.to_lowercase()))
    }

    /// Where a text holds them first: what stands before, they, and after.
    fn split<'t>(&self, text: &'t str) -> Option<(&'t str, &'t str, &'t str)> {
        // In small letters a text may be longer: a place in it is found again
        // in the text itself by the letters before it.
        let small = text.to_lowercase();
        let found = small.find(&self.0)?;
        let place = |upto: usize| {
            let mut long = 0;
            let mut letters = text.char_indices();
            let past = letters.find(|(_, letter)| {
                let is_past = long >= upto;
                long += letter.to_lowercase().map(char::len_utf8).sum::<usize>();
                is_past
            });
            past.map_or(text.len(), |(at, _)| at)
        };
        let (start, end) = (place(found), place(found + self.0.len()));
        Some((text.get(..start)?, text.get(start..end)?, text.get(end..)?))
    }

    /// The first text of `part` that holds them, taken apart there.
    fn in_part<'p>(&self, part: &'p Part) -> Option<(&'p str, &'p str, &'p str)> {
        let names = [&part.name, &part.said].into_iter().flatten();
        let own = std::iter::once(&part.words.text);
        let fields = part.fields.iter().map(|field| &field.value.text);
        own.chain(fields)
            .chain(names)
            .find_map(|text| self.split(text))
    }

    /// Whether a line holds them.
    #[must_use]
    pub fn are_in(&self, parts: &[Part]) -> bool {
        parts.iter().any(|part| self.in_part(part).is_some())
    }
}

/// A line that holds the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Hit {
    /// The id of its row.
    pub row: String,
    /// When it was written: `28 December, 14:05:09`.
    pub time: Option<String>,
    /// What the part is that holds them.
    pub who: Who,
    /// The tool, of a call.
    pub tool: Option<String>,
    /// What stands before the words, they as the line has them, and after.
    pub before: String,
    /// The words.
    pub words: String,
    /// What stands after them.
    pub after: String,
}

/// The answer of a search.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Found {
    /// The lines, the newest first.
    pub hits: Vec<Hit>,
    /// How many lines were looked through.
    #[ts(type = "number")]
    pub looked: u64,
    /// The line to look on from, when there are more before it.
    pub next: Option<String>,
    /// How far the first read is, of 1, while it goes on: there are more lines
    /// than were looked through.
    pub first_read: Option<f64>,
}

/// How far a search is.
#[derive(Debug, Default)]
pub struct Search {
    /// Those found.
    pub hits: Vec<Hit>,
    /// How many of the lines, from the end, are still to be looked through.
    pub left: usize,
}

impl Search {
    /// The next lines whose texts are asked for: those before what was looked
    /// through, so many as one question holds; none when it is over.
    #[must_use]
    pub fn next<'p>(&self, places: &'p [Place], hits: usize, most: Most) -> Option<&'p [Place]> {
        if self.hits.len() >= hits {
            return None;
        }
        let next = places.get(back(places, self.left, most))?;
        (!next.is_empty()).then_some(next)
    }
}

/// What a search looks for, and how it says what it finds.
#[derive(Debug, Clone)]
pub struct Look {
    /// The words.
    pub words: Words,
    /// The agent of the session.
    pub agent: String,
    /// The zone its times are said in.
    pub zone: Zone,
}

impl Look {
    /// `search` gone on through `places`, the newest first, whose texts are
    /// `texts`; it stops at the line that fills the answer. Computation.
    #[must_use]
    pub fn on(
        &self,
        mut search: Search,
        places: &[Place],
        texts: &HashMap<Uuid, LineText>,
        params: &Params,
    ) -> Search {
        for place in places.iter().rev() {
            if search.hits.len() >= params.find.hits {
                break;
            }
            search.left = search.left.saturating_sub(1);
            let line = texts.get(&place.id);
            search.hits.extend(self.hit(place, line, params));
        }
        search
    }

    fn hit(&self, place: &Place, line: Option<&LineText>, params: &Params) -> Option<Hit> {
        let parts = parts(&self.agent, place, line, &params.refusals);
        let (part, (before, words, after)) = parts
            .iter()
            .find_map(|part| Some((part, self.words.in_part(part)?)))?;
        let around = params.find.around_chars;
        let wall = place.at.map(|at| self.zone.wall(at));
        Some(Hit {
            row: place.id.to_string(),
            time: wall.map(|wall| wall.format("%-d %B, %H:%M:%S").to_string()),
            who: part.who,
            tool: part.name.clone().filter(|_| part.who == Who::Called),
            before: last(before, around),
            words: words.to_string(),
            after: after.chars().take(around).collect(),
        })
    }
}

/// The last `most` letters of a text.
fn last(text: &str, most: usize) -> String {
    let start = text.chars().count().saturating_sub(most);
    text.chars().skip(start).collect()
}

/// What a line shows, nothing folded.
#[must_use]
pub(crate) fn parts(
    agent: &str,
    place: &Place,
    line: Option<&LineText>,
    refusals: &[Refusal],
) -> Vec<Part> {
    let source = Source {
        agent,
        kind: line.and_then(|line| line.kind.as_deref()),
        is_talk: place.is_talk,
    };
    let text = line.and_then(|line| line.text.as_deref());
    taken(text, source, refusals, None).parts
}

#[cfg(test)]
#[path = "tests/find.rs"]
mod tests;
