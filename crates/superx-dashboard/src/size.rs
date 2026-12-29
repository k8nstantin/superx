//! The size of a model's token: how many characters of text one holds. And the
//! one size, in which the tokens of every model are held against each other.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::facts::{Piece, Text};
use crate::params::SizeOf;
use crate::work::Worked;

/// What is counted for one model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counted {
    /// Its replies that wrote text alone.
    pub replies: u64,
    /// The characters of their text.
    pub chars: u64,
    /// Their tokens written.
    pub tokens: u64,
    /// All the tokens it wrote.
    pub written: u64,
    /// Of those, the ones of the last thirty days.
    pub lately: u64,
    /// Whether its lines do not count the tokens of thinking: its size is
    /// "about".
    pub is_about: bool,
}

impl Counted {
    /// Characters for a token; none with under `least` replies of text alone.
    #[must_use]
    pub fn size(&self, least: u64) -> Option<f64> {
        let is_enough = self.replies >= least.max(1) && self.tokens > 0;
        is_enough.then_some(self.chars as f64 / self.tokens as f64)
    }
}

/// A reply's tokens against the one size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// Times this, they are tokens of the one size.
    By(f64),
    /// Its model has no size; the bit is the model's among those without one,
    /// and none while the sizes are not made yet.
    Without(u64),
}

/// The sizes of one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sizes {
    /// Each model with a reply; none is the model no line names.
    pub models: BTreeMap<Option<Text>, Counted>,
    /// The model of the one size, and that size.
    pub one: Option<(Option<Text>, f64)>,
    /// The least replies a size is made of.
    pub least: u64,
    /// The models without a size, each at the place of its bit.
    without: Vec<Option<Text>>,
}

/// Whether a reply wrote text alone: no call, and no thinking. An agent whose
/// lines count the tokens of thinking says it by a count of 0; one whose lines
/// do not, by holding no thinking.
fn wrote_text_alone(piece: &Piece) -> bool {
    let wrote = piece.wrote;
    let is_plain = match wrote.thought {
        None => piece.tokens.thinking == Some(0),
        Some(thought) => !thought,
    };
    is_plain && !wrote.called && wrote.chars > 0 && piece.tokens.written > 0
}

impl Sizes {
    /// The sizes that `replies` give, by the parameter `of`. While that names
    /// no model, the one size is that of the model that wrote the most since
    /// `month`: one no longer at work is no measure for those that are.
    #[must_use]
    pub fn of(replies: &[Worked<'_>], of: &SizeOf, month: DateTime<Utc>) -> Self {
        let mut models: BTreeMap<Option<Text>, Counted> = BTreeMap::new();
        for worked in replies {
            let piece = &worked.reply.piece;
            let counted = models.entry(worked.mind.model.clone()).or_default();
            counted.written = counted.written.saturating_add(piece.tokens.written);
            if worked.at() >= month {
                counted.lately = counted.lately.saturating_add(piece.tokens.written);
            }
            if wrote_text_alone(piece) {
                counted.replies += 1;
                counted.chars = counted.chars.saturating_add(piece.wrote.chars);
                counted.tokens = counted.tokens.saturating_add(piece.tokens.written);
                counted.is_about |= piece.wrote.thought.is_some();
            }
        }
        let least = of.min_replies;
        let sized = |(model, counted): (&Option<Text>, &Counted)| {
            Some((
                model.clone(),
                counted.size(least)?,
                (counted.lately, counted.written),
            ))
        };
        let sized: Vec<(Option<Text>, f64, (u64, u64))> = models.iter().filter_map(sized).collect();
        let named = sized
            .iter()
            .find(|(model, ..)| model.as_deref() == Some(of.model.as_str()));
        let most = sized.iter().max_by_key(|(_, _, wrote)| *wrote);
        let one = named
            .or(most)
            .map(|(model, size, _)| (model.clone(), *size));
        let without = models
            .iter()
            .filter(|(_, counted)| counted.size(least).is_none());
        Self {
            without: without.map(|(model, _)| model.clone()).collect(),
            models,
            one,
            least,
        }
    }

    /// The size of a model; none when it has too few replies of text alone.
    #[must_use]
    pub fn size(&self, model: &Option<Text>) -> Option<f64> {
        self.models.get(model)?.size(self.least)
    }

    /// What the tokens of a model are against the one size.
    #[must_use]
    pub fn scale(&self, model: &Option<Text>) -> Scale {
        let by = self.size(model).zip(self.one.as_ref());
        if let Some((size, (_, one))) = by {
            return Scale::By(size / one);
        }
        let place = self.without.iter().position(|other| other == model);
        Scale::Without(place.map_or(0, bit))
    }

    /// The models without a size whose bits are in `mask`.
    pub fn without(&self, mask: u64) -> impl Iterator<Item = &Option<Text>> {
        let places = self.without.iter().enumerate();
        places
            .filter(move |(place, _)| mask & bit(*place) != 0)
            .map(|(_, model)| model)
    }
}

/// The bit of the model at `place` among those without a size. A mask has as
/// many bits as a u64; every model past them shares the last.
fn bit(place: usize) -> u64 {
    let last = u64::BITS - 1;
    1_u64 << u32::try_from(place).map_or(last, |place| place.min(last))
}

#[cfg(test)]
#[path = "tests/sizes.rs"]
mod tests;
