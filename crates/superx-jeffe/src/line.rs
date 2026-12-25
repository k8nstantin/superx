//! A line's parsed copy.
//!
//! The line's text is what is kept; the copy is there to be queried. A line
//! the engine would not take as a copy is written as its text alone.

use serde_json::Value as Json;
use surrealdb::types::{Array, Decimal, Number, Object, Value};

use crate::weigh::{Weight, ENGINE};

/// The most levels a copy may nest: one less than the engine takes, since an
/// event holds the copy one level down.
pub const MOST_LEVELS: usize = ENGINE.levels - 1;

/// Why a line has no parsed copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoCopy {
    /// It nests deeper than allowed.
    #[error("it nests deeper than {levels} levels")]
    TooDeep {
        /// The levels allowed.
        levels: usize,
    },
    /// It holds more parts than the engine reads.
    #[error("it holds {parts} parts")]
    TooManyParts {
        /// The parts of the copy.
        parts: usize,
    },
    /// With its text it is larger than one message.
    #[error("with its text it is about {bytes} bytes")]
    TooLarge {
        /// The bytes of both.
        bytes: usize,
    },
}

/// The parsed copy of a line of `text_bytes`, no deeper than `levels` (never
/// more than [`MOST_LEVELS`]).
///
/// A null stays, a whole number up to the largest `u64` stays exact, one
/// beyond it is a float. A line that is no object is put in one, under
/// `value`, which counts as a level.
///
/// # Errors
///
/// [`NoCopy`] when the engine would not take the copy; the line is then
/// written as its text alone.
pub fn parsed_copy(line: &Json, levels: usize, text_bytes: usize) -> Result<Object, NoCopy> {
    let levels = levels.min(MOST_LEVELS);
    let too_deep = NoCopy::TooDeep { levels };
    let copy = if let Json::Object(_) = line {
        match copied(line, levels) {
            Some(Value::Object(object)) => object,
            _ => return Err(too_deep),
        }
    } else {
        let inner = levels
            .checked_sub(1)
            .and_then(|left| copied(line, left))
            .ok_or(too_deep)?;
        crate::rows::object([("value", inner)])
    };
    let weight = Weight::of_object(&copy);
    // Room for the rest of the row, and for the event around the copy.
    let most_parts = ENGINE.parts - ENGINE.parts / 100;
    if weight.parts > most_parts {
        return Err(NoCopy::TooManyParts {
            parts: weight.parts,
        });
    }
    let bytes = weight.bytes().saturating_add(text_bytes);
    if bytes > ENGINE.bytes {
        return Err(NoCopy::TooLarge { bytes });
    }
    Ok(copy)
}

/// A JSON value as the substrate's, or `None` when it nests deeper than
/// `left` levels. It calls itself `left` times at the most.
fn copied(json: &Json, left: usize) -> Option<Value> {
    Some(match json {
        Json::Null => Value::Null,
        Json::Bool(bool) => Value::Bool(*bool),
        Json::String(text) => Value::String(text.clone()),
        Json::Number(number) => Value::Number(exact(number)),
        Json::Array(items) => {
            let left = left.checked_sub(1)?;
            let items: Option<Vec<Value>> = items.iter().map(|item| copied(item, left)).collect();
            Value::Array(Array::from(items?))
        }
        Json::Object(fields) => {
            let left = left.checked_sub(1)?;
            let mut object = Object::new();
            for (name, value) in fields {
                object.insert(name.as_str(), copied(value, left)?);
            }
            Value::Object(object)
        }
    })
}

/// A number without loss where the substrate has one: whole numbers up to the
/// largest `u64`, and floats.
fn exact(number: &serde_json::Number) -> Number {
    if let Some(whole) = number.as_i64() {
        Number::Int(whole)
    } else if let Some(whole) = number.as_u64() {
        Number::Decimal(Decimal::from(whole))
    } else {
        Number::Float(number.as_f64().unwrap_or(f64::NAN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn nested(levels: usize) -> Json {
        (0..levels).fold(json!(1), |inner, _| json!({ "k": inner }))
    }

    #[test]
    fn nulls_and_numbers_are_kept_as_they_are() {
        let line = json!({ "none": null, "most": u64::MAX, "least": i64::MIN, "float": 0.1, "list": [null, true, "x"] });
        let copy = parsed_copy(&line, 15, 0).expect("a copy");
        assert_eq!(copy.get("none"), Some(&Value::Null));
        assert_eq!(
            copy.get("most"),
            Some(&Value::Number(Number::Decimal(Decimal::from(u64::MAX))))
        );
        assert_eq!(
            copy.get("least"),
            Some(&Value::Number(Number::Int(i64::MIN)))
        );
        assert_eq!(copy.get("float"), Some(&Value::Number(Number::Float(0.1))));
        let list = vec![Value::Null, Value::Bool(true), Value::String("x".into())];
        assert_eq!(copy.get("list"), Some(&Value::Array(Array::from(list))));
        let beyond: Json = serde_json::from_str(r#"{"n":18446744073709551616}"#).expect("JSON");
        let copy = parsed_copy(&beyond, 15, 0).expect("a copy");
        assert_eq!(
            copy.get("n"),
            Some(&Value::Number(Number::Float(18_446_744_073_709_551_616.0)))
        );
    }

    #[test]
    fn the_copy_is_made_at_the_level_limit_and_not_one_over() {
        assert!(parsed_copy(&nested(15), 15, 0).is_ok());
        assert_eq!(
            parsed_copy(&nested(16), 15, 0),
            Err(NoCopy::TooDeep { levels: 15 })
        );
        assert_eq!(
            parsed_copy(&nested(16), 40, 0),
            Err(NoCopy::TooDeep { levels: 15 }),
            "no more than the engine takes"
        );
        assert!(parsed_copy(&nested(3), 3, 0).is_ok());
        assert_eq!(
            parsed_copy(&nested(4), 3, 0),
            Err(NoCopy::TooDeep { levels: 3 })
        );
    }

    #[test]
    fn a_line_that_is_no_object_is_put_in_one_and_that_is_a_level() {
        let copy = parsed_copy(&json!("text"), 1, 0).expect("a copy");
        assert_eq!(copy.get("value"), Some(&Value::String("text".into())));
        let list = |levels: usize| (0..levels).fold(json!(1), |inner, _| json!([inner]));
        assert!(parsed_copy(&list(14), 15, 0).is_ok());
        assert_eq!(
            parsed_copy(&list(15), 15, 0),
            Err(NoCopy::TooDeep { levels: 15 })
        );
        assert_eq!(
            parsed_copy(&json!(1), 0, 0),
            Err(NoCopy::TooDeep { levels: 0 })
        );
    }

    #[test]
    fn a_line_of_too_many_parts_or_too_large_with_its_text_has_no_copy() {
        let numbers = json!({ "n": vec![1; 500_000] });
        assert!(
            matches!(parsed_copy(&numbers, 15, 0), Err(NoCopy::TooManyParts { parts }) if parts > 1_000_000)
        );
        let line = json!({ "t": "x".repeat(1_000) });
        assert!(parsed_copy(&line, 15, 1_000).is_ok());
        assert!(matches!(
            parsed_copy(&line, 15, 64 << 20),
            Err(NoCopy::TooLarge { .. })
        ));
    }
}
