//! One transcript line turned into what is written: a function of the line's
//! bytes and the roles, with no kernel and no clock in it.
//!
//! A line that is valid UTF-8 and parses as a JSON object is a message; a
//! line of white space only is nothing; every other line is captured whole
//! as an unparsed event. No field is required: a line missing every field
//! below is still a message. The kernel captures raw; recon parses.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

/// The field a line's type is read from.
pub const TYPE: &str = "type";
/// The field a line's text is read from.
pub const CONTENT: &str = "content";
/// The field a line's step number is read from.
pub const STEP_INDEX: &str = "step_index";
/// The field a line's own time is read from.
pub const CREATED_AT: &str = "created_at";
/// The key of the roles that stands for every type they do not name.
pub const OTHER: &str = "*";

/// The role each line type is captured under (`attr_antigravity_roles`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roles {
    by_type: BTreeMap<String, String>,
    other: String,
}

impl Roles {
    /// Roles from type → role, refused unless it holds [`OTHER`] and every
    /// type and role is a non-empty string.
    #[must_use]
    pub fn new(mut by_type: BTreeMap<String, String>) -> Option<Self> {
        if by_type.iter().any(|(t, r)| t.is_empty() || r.is_empty()) {
            return None;
        }
        let other = by_type.remove(OTHER)?;
        Some(Self { by_type, other })
    }

    /// Roles from fixed pairs and the role of every other type.
    #[must_use]
    pub fn fixed(pairs: &[(&str, &str)], other: &str) -> Self {
        let by_type = pairs
            .iter()
            .map(|(t, r)| ((*t).to_string(), (*r).to_string()))
            .collect();
        Self {
            by_type,
            other: other.to_string(),
        }
    }

    /// The role of a line of type `ty`; a line with no type, or a type the
    /// roles do not name, takes the role of [`OTHER`].
    #[must_use]
    pub fn role(&self, ty: Option<&str>) -> &str {
        ty.and_then(|t| self.by_type.get(t)).unwrap_or(&self.other)
    }

    /// Every type and its role, [`OTHER`] among them, as they were given.
    #[must_use]
    pub fn entries(&self) -> BTreeMap<&str, &str> {
        let mut out: BTreeMap<&str, &str> = self
            .by_type
            .iter()
            .map(|(t, r)| (t.as_str(), r.as_str()))
            .collect();
        out.insert(OTHER, &self.other);
        out
    }
}

/// What one line is written as.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// A line of white space only: it moves the offset and is no row.
    Nothing,
    /// A `message` row.
    Message(Message),
    /// A `transcript_event` of kind `unparsed`.
    Unparsed(Unparsed),
}

/// A line that is a JSON object.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The role its type is captured under.
    pub role: String,
    /// The line's `content` when it is a string, else the empty string.
    pub content: String,
    /// The line's `step_index` when it is an integer.
    pub seq: Option<i64>,
    /// The line's `created_at` when it parses as RFC 3339.
    pub emitted_at: Option<DateTime<Utc>>,
    /// The whole object.
    pub object: serde_json::Value,
    /// The line's text exactly as read, without its newline.
    pub text: String,
}

/// A line that is not a JSON object, held whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unparsed {
    /// The line's text; for a line that is not valid UTF-8, its text with
    /// each invalid sequence replaced by U+FFFD.
    pub text: String,
    /// Whether the line was not valid UTF-8.
    pub lossy: bool,
}

/// What `bytes`, one line without its newline, is written as.
#[must_use]
pub fn read(bytes: &[u8], roles: &Roles) -> Written {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Written::Unparsed(Unparsed {
            text: String::from_utf8_lossy(bytes).into_owned(),
            lossy: true,
        });
    };
    if text.trim().is_empty() {
        return Written::Nothing;
    }
    let object = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(object @ serde_json::Value::Object(_)) => object,
        _ => {
            return Written::Unparsed(Unparsed {
                text: text.to_string(),
                lossy: false,
            })
        }
    };
    let role = roles
        .role(object.get(TYPE).and_then(serde_json::Value::as_str))
        .to_string();
    // safe-because: a line with no content, or content that is not a string, has the empty string (spec step 5).
    let content = object
        .get(CONTENT)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string();
    let seq = object.get(STEP_INDEX).and_then(serde_json::Value::as_i64);
    let emitted_at = object
        .get(CREATED_AT)
        .and_then(serde_json::Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.with_timezone(&Utc));
    Written::Message(Message {
        role,
        content,
        seq,
        emitted_at,
        object,
        text: text.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles() -> Roles {
        let pairs = [
            ("USER_INPUT", "user"),
            ("PLANNER_RESPONSE", "assistant"),
            ("GENERIC", "tool"),
            (OTHER, "system"),
        ];
        Roles::new(
            pairs
                .iter()
                .map(|(t, r)| ((*t).to_string(), (*r).to_string()))
                .collect(),
        )
        .expect("roles")
    }

    fn message(line: &str) -> Message {
        let written = read(line.as_bytes(), &roles());
        if let Written::Message(m) = written {
            Some(m)
        } else {
            None
        }
        .expect("a message")
    }

    fn unparsed(bytes: &[u8]) -> Unparsed {
        let written = read(bytes, &roles());
        if let Written::Unparsed(u) = written {
            Some(u)
        } else {
            None
        }
        .expect("an unparsed line")
    }

    #[test]
    fn each_type_gets_its_role_and_every_other_line_the_role_of_the_star() {
        for (ty, role) in [
            ("USER_INPUT", "user"),
            ("PLANNER_RESPONSE", "assistant"),
            ("GENERIC", "tool"),
        ] {
            assert_eq!(
                message(&format!(r#"{{"type":"{ty}","content":"x"}}"#)).role,
                role,
                "{ty}"
            );
        }
        for line in [
            r#"{"type":"CHECKPOINT"}"#,
            r#"{"content":"no type"}"#,
            r#"{"type":7}"#,
        ] {
            assert_eq!(message(line).role, "system", "{line}");
        }
    }

    #[test]
    fn a_line_missing_its_fields_is_still_a_message_and_keeps_its_text_whole() {
        let line = r#"{"type":"PLANNER_RESPONSE","step_index":1.5,"created_at":"yesterday","tool_calls":[{"a":null}]}"#;
        let m = message(line);
        assert_eq!(
            m.content, "",
            "a reply with no content has the empty string"
        );
        assert_eq!(m.seq, None, "a step_index that is not an integer is no seq");
        assert_eq!(
            m.emitted_at, None,
            "a created_at that is not RFC 3339 is no time"
        );
        assert_eq!(m.text, line, "the text exactly as read");
        assert_eq!(
            m.object
                .get("tool_calls")
                .and_then(|v| v.get(0))
                .and_then(|v| v.get("a")),
            Some(&serde_json::Value::Null)
        );
        let full = message(
            r#"{"type":"USER_INPUT","content":"hi","step_index":4,"created_at":"2026-12-21T10:00:00.5-04:00"}"#,
        );
        assert_eq!((full.content.as_str(), full.seq), ("hi", Some(4)));
        assert_eq!(
            full.emitted_at.map(|t| t.to_rfc3339()),
            Some("2026-12-21T14:00:00.500+00:00".to_string())
        );
        assert_eq!(
            message("{}").role,
            "system",
            "the empty object is a message"
        );
    }

    #[test]
    fn a_line_that_is_not_a_json_object_is_unparsed_and_held_whole() {
        assert_eq!(
            unparsed(b"not json {"),
            Unparsed {
                text: "not json {".to_string(),
                lossy: false
            }
        );
        assert_eq!(
            unparsed(b"[1,2]"),
            Unparsed {
                text: "[1,2]".to_string(),
                lossy: false
            }
        );
        assert_eq!(
            unparsed(b"\"a string\""),
            Unparsed {
                text: "\"a string\"".to_string(),
                lossy: false
            }
        );
        let bad = unparsed(b"{\"a\":\"\xff\xfe\"}");
        assert!(bad.lossy, "a line that is not valid UTF-8 is marked lossy");
        assert_eq!(bad.text, "{\"a\":\"\u{FFFD}\u{FFFD}\"}");
    }

    #[test]
    fn a_line_of_white_space_only_is_nothing() {
        for line in ["", " ", "\t \r"] {
            assert_eq!(
                read(line.as_bytes(), &roles()),
                Written::Nothing,
                "{line:?}"
            );
        }
    }

    #[test]
    fn roles_without_the_star_or_with_an_empty_name_are_refused() {
        let of = |pairs: &[(&str, &str)]| {
            Roles::new(
                pairs
                    .iter()
                    .map(|(t, r)| ((*t).to_string(), (*r).to_string()))
                    .collect(),
            )
        };
        assert!(of(&[("USER_INPUT", "user")]).is_none(), "no *");
        assert!(
            of(&[(OTHER, "system"), ("GENERIC", "")]).is_none(),
            "an empty role"
        );
        assert!(
            of(&[(OTHER, "system"), ("", "user")]).is_none(),
            "an empty type"
        );
        let roles = of(&[(OTHER, "system"), ("GENERIC", "assistant")]).expect("roles");
        assert_eq!(roles.role(Some("GENERIC")), "assistant");
        assert_eq!(roles.entries().len(), 2);
    }
}
