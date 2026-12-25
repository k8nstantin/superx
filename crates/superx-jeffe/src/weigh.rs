//! What a write weighs, before it is sent.
//!
//! The engine drops, without a word, a message it takes as too nested or as
//! holding too many parts (specs/kernel/624_superx_jeffe.xml, e1 to e3). So
//! every write is weighed first, and what is over is refused here.

use std::ops::Bound;

use surrealdb::types::{Number, Object, ToSql, Value};

use crate::error::{Answer, Failure};
use crate::rows::{NewEvent, NewMessage, Rows};

/// What the live engine takes, and how it counts.
pub(crate) struct Engine {
    /// Levels of a value in a field of a row.
    pub(crate) levels: usize,
    /// Parts of one message.
    pub(crate) parts: usize,
    /// Bytes of one message.
    pub(crate) bytes: usize,
    /// Bytes a part takes besides its text, about.
    part_bytes: usize,
    /// Parts of a value that is one thing: a table and what it holds.
    simple: usize,
    /// Parts of a value made of several, never too few.
    compound: usize,
    /// Parts of a row besides its values.
    row: usize,
}

// skill-allow: §9-const — the live engine's own, measured on SurrealDB 3.1.4 (specs/kernel/624_superx_jeffe.xml, e1 to e4): more is never answered
pub(crate) const ENGINE: Engine = Engine {
    levels: 16,
    parts: 1_000_000,
    bytes: 64 << 20,
    part_bytes: 48,
    simple: 2,
    compound: 8,
    row: 64,
};

/// How deep, how many parts and how much text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Weight {
    /// Objects and lists inside one another; a bare value is 0.
    pub(crate) levels: usize,
    /// The engine's parts, counted never too few.
    pub(crate) parts: usize,
    /// Bytes of text.
    pub(crate) text: usize,
}

impl Weight {
    /// Two values beside each other.
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            levels: self.levels.max(other.levels),
            parts: self.parts.saturating_add(other.parts),
            text: self.text.saturating_add(other.text),
        }
    }

    /// About how many bytes it is on the wire.
    pub(crate) fn bytes(self) -> usize {
        self.parts
            .saturating_mul(ENGINE.part_bytes)
            .saturating_add(self.text)
    }

    /// Text beside other values.
    pub(crate) fn of_text(text: &str) -> Self {
        Self {
            levels: 0,
            parts: ENGINE.simple,
            text: text.len(),
        }
    }

    /// A value and all that is in it.
    pub(crate) fn of_value(value: &Value) -> Self {
        Self::of_all(vec![(value, 0)])
    }

    /// An object held in a field.
    pub(crate) fn of_object(object: &Object) -> Self {
        let own = Self {
            levels: 1,
            parts: ENGINE.simple,
            text: 0,
        };
        own.and(Self::of_all(keyed(object, 1).collect()))
            .and(keys(object))
    }

    /// A message as the row it becomes.
    pub(crate) fn of_message(message: &NewMessage) -> Self {
        let raw = message
            .raw
            .as_ref()
            .map_or(Self::default(), Self::of_object);
        let line = message
            .raw_text
            .as_deref()
            .map_or(Self::default(), Self::of_text);
        raw.and(line)
            .and(Self::of_text(&message.role))
            .and(Self::of_text(&message.content))
            .and(Self::of_row())
    }

    /// An event as the row it becomes.
    pub(crate) fn of_event(event: &NewEvent) -> Self {
        Self::of_object(&event.payload)
            .and(Self::of_text(&event.event))
            .and(Self::of_row())
    }

    /// A row besides its values: its id, its time, the names of its fields.
    fn of_row() -> Self {
        Self {
            levels: 0,
            parts: ENGINE.row,
            text: 0,
        }
    }

    /// Walks values without calling itself, however deep they nest.
    fn of_all(mut left: Vec<(&Value, usize)>) -> Self {
        let mut all = Self::default();
        while let Some((value, above)) = left.pop() {
            all = all.and(own(value, above));
            match value {
                Value::Array(items) => left.extend(items.iter().map(|item| (item, above + 1))),
                Value::Set(items) => left.extend(items.iter().map(|item| (item, above + 1))),
                Value::Object(object) => {
                    all = all.and(keys(object));
                    left.extend(keyed(object, above + 1));
                }
                Value::Range(range) => {
                    left.extend(
                        [&range.start, &range.end]
                            .into_iter()
                            .filter_map(bound)
                            .map(|end| (end, above + 1)),
                    );
                }
                Value::None
                | Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Bytes(_)
                | Value::Duration(_)
                | Value::Datetime(_)
                | Value::Uuid(_)
                | Value::Geometry(_)
                | Value::Table(_)
                | Value::RecordId(_)
                | Value::File(_)
                | Value::Regex(_) => {}
            }
        }
        all
    }
}

fn keyed(object: &Object, above: usize) -> impl Iterator<Item = (&Value, usize)> {
    object.values().map(move |value| (value, above))
}

/// The keys of an object: a part each, and their text.
fn keys(object: &Object) -> Weight {
    Weight {
        levels: 0,
        parts: object.len(),
        text: object.keys().map(String::len).sum(),
    }
}

fn bound(bound: &Bound<Value>) -> Option<&Value> {
    match bound {
        Bound::Included(value) | Bound::Excluded(value) => Some(value),
        Bound::Unbounded => None,
    }
}

/// A value without what is in it, `above` levels down.
fn own(value: &Value, above: usize) -> Weight {
    let (parts, text) = match value {
        Value::None
        | Value::Null
        | Value::Bool(_)
        | Value::Number(Number::Int(_) | Number::Float(_)) => (ENGINE.simple, 0),
        Value::String(text) => (ENGINE.simple, text.len()),
        Value::Array(_) | Value::Set(_) | Value::Object(_) => {
            return Weight {
                levels: above + 1,
                parts: ENGINE.simple,
                text: 0,
            };
        }
        Value::Range(_) => {
            return Weight {
                levels: above + 1,
                parts: ENGINE.compound,
                text: 0,
            }
        }
        Value::Bytes(bytes) => (ENGINE.compound, bytes.len()),
        // Each part of a shape is written with a letter at least.
        Value::Geometry(_) => {
            let written = value.to_sql().len();
            (ENGINE.compound.saturating_add(written), written)
        }
        Value::RecordId(id) => (ENGINE.compound, id.to_sql().len()),
        Value::Table(_) | Value::File(_) | Value::Regex(_) => {
            (ENGINE.compound, value.to_sql().len())
        }
        Value::Number(Number::Decimal(_))
        | Value::Duration(_)
        | Value::Datetime(_)
        | Value::Uuid(_) => (ENGINE.compound, 0),
    };
    Weight {
        levels: above,
        parts,
        text,
    }
}

/// What the rows weigh; an error, naming the row, when the engine would not
/// answer them.
pub(crate) fn check(rows: &Rows) -> Answer<Weight> {
    let mut all = Weight::default();
    for (_, row) in rows.iter() {
        for value in row.fields.values() {
            let field = Weight::of_value(value);
            if field.levels > ENGINE.levels {
                return Err(Failure::TooDeep {
                    row: row.id.clone(),
                    levels: field.levels,
                    most: ENGINE.levels,
                });
            }
            all = all.and(field);
        }
        all = all.and(Weight::of_row());
        if all.parts >= ENGINE.parts {
            return Err(Failure::TooManyParts {
                row: row.id.clone(),
                parts: all.parts,
                most: ENGINE.parts,
            });
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use surrealdb::types::Array;

    /// `levels` objects one inside the other.
    fn nested(levels: usize) -> Value {
        (0..levels).fold(Value::Bool(true), |inner, _| {
            let mut object = Object::new();
            object.insert("k", inner);
            Value::Object(object)
        })
    }

    #[test]
    fn levels_are_counted_and_a_bare_value_has_none() {
        assert_eq!(Weight::of_value(&nested(0)).levels, 0);
        assert_eq!(Weight::of_value(&nested(16)).levels, 16);
        let list = Value::Array(Array::from(vec![nested(3), nested(1)]));
        assert_eq!(Weight::of_value(&list).levels, 4);
        let object = nested(5).into_object().expect("an object");
        assert_eq!(
            Weight::of_object(&object),
            Weight::of_value(&nested(5)),
            "both ways of weighing agree"
        );
    }

    #[test]
    fn a_very_deep_value_is_weighed_without_a_deep_stack() {
        let deep = nested(20_000);
        assert_eq!(Weight::of_value(&deep).levels, 20_000);
        // Taking it apart level by level: dropping it whole would call itself.
        let mut left = Some(deep);
        while let Some(Value::Object(object)) = left {
            left = object.into_inner().remove("k");
        }
    }

    #[test]
    fn a_number_is_two_parts_and_a_key_is_one() {
        let numbers = Value::Array(Array::from(vec![Value::Number(7.into()); 100]));
        assert_eq!(Weight::of_value(&numbers).parts, 202);
        assert_eq!(Weight::of_value(&nested(1)).parts, 5);
    }
}
