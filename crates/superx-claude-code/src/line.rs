//! One transcript line turned into what is written: a function of the line's
//! bytes, with no kernel and no clock in it.
//!
//! A line that is a JSON object is a message when its type is `user` or
//! `assistant`, and an event of its own type when it is any other. A line of
//! white space only is nothing; every other line is captured whole as an
//! unparsed event. No field is required. The kernel captures raw; recon
//! parses.

use chrono::{DateTime, Utc};
use serde_json::Value as Json;

/// The types of the lines that are messages: Claude Code's format, not a
/// policy. A role depends on what a `user` line holds, not on its type alone.
const USER: &str = "user";
const ASSISTANT: &str = "assistant";
/// What a `user` line's `origin.kind` says when the operator wrote it.
const HUMAN: &str = "human";
/// The type of a block of text.
const TEXT: &str = "text";
/// The type of a block that holds what a tool answered.
const TOOL_RESULT: &str = "tool_result";

/// What one line is written as.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// A line of white space only: it moves the offset and is no row.
    Nothing,
    /// A `message` row.
    Message(Message),
    /// A `transcript_event` of the line's own type.
    Event(Event),
    /// A `transcript_event` of kind `unparsed`.
    Unparsed(Unparsed),
}

/// A line of the conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Whose words it holds: `user`, `assistant`, `tool` or `system`.
    pub role: &'static str,
    /// Its readable text; empty when it has none.
    pub content: String,
    /// The line's `timestamp` when it parses as RFC 3339.
    pub emitted_at: Option<DateTime<Utc>>,
    /// The whole object.
    pub object: Json,
    /// The line's text exactly as read, without its newline.
    pub text: String,
}

/// A line that is a JSON object and no message.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The line's own type; empty when it has none.
    pub kind: String,
    /// The whole object.
    pub object: Json,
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

/// Whether a line of `text` is none: it makes no row and is not counted.
fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Whether the line `bytes` is counted as captured: every one that is not
/// blank. Text that is not UTF-8 is not.
#[must_use]
pub fn is_counted(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).map_or(true, |text| !is_blank(text))
}

/// What `bytes`, one line without its newline, is written as.
#[must_use]
pub fn read(bytes: &[u8]) -> Written {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Written::Unparsed(Unparsed {
            text: String::from_utf8_lossy(bytes).into_owned(),
            lossy: true,
        });
    };
    if is_blank(text) {
        return Written::Nothing;
    }
    let text = text.to_string();
    let object = match serde_json::from_str::<Json>(&text) {
        Ok(object @ Json::Object(_)) => object,
        _ => return Written::Unparsed(Unparsed { text, lossy: false }),
    };
    let kind = text_at(&object, "/type");
    let role = match kind {
        Some(ASSISTANT) => ASSISTANT,
        Some(USER) => role_of_user_line(&object),
        Some(_) | None => {
            // A line without a type has the empty kind, as the contract says.
            let kind = kind.unwrap_or("").to_string();
            return Written::Event(Event { kind, object, text });
        }
    };
    let emitted_at = text_at(&object, "/timestamp")
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.with_timezone(&Utc));
    Written::Message(Message {
        role,
        content: content_of(&object),
        emitted_at,
        object,
        text,
    })
}

fn text_at<'a>(json: &'a Json, pointer: &str) -> Option<&'a str> {
    json.pointer(pointer).and_then(Json::as_str)
}

/// The blocks of a message's content; none when it is not a list of them.
fn blocks(object: &Json) -> &[Json] {
    let content = object.pointer("/message/content").and_then(Json::as_array);
    content.map_or(&[], Vec::as_slice)
}

/// Whose words a line of type `user` holds: the operator's, a tool's answer,
/// or what Claude Code put there itself.
fn role_of_user_line(object: &Json) -> &'static str {
    let is_result = |block: &Json| text_at(block, "/type") == Some(TOOL_RESULT);
    if text_at(object, "/origin/kind") == Some(HUMAN) {
        USER
    } else if blocks(object).iter().any(is_result) {
        "tool"
    } else {
        "system"
    }
}

/// A message's readable text: its content when that is text; of a list, the
/// text of each block of text and of each tool's answer that is text, one
/// after the other.
fn content_of(object: &Json) -> String {
    if let Some(text) = text_at(object, "/message/content") {
        return text.to_string();
    }
    let text_of = |block: &Json| match text_at(block, "/type") {
        Some(TEXT) => text_at(block, "/text").map(str::to_string),
        Some(TOOL_RESULT) => text_at(block, "/content").map(str::to_string),
        Some(_) | None => None, // its parsed copy and the line's text hold it
    };
    let texts: Vec<String> = blocks(object).iter().filter_map(text_of).collect();
    texts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(line: &str) -> Message {
        let found = match read(line.as_bytes()) {
            Written::Message(m) => Some(m),
            Written::Nothing | Written::Event(_) | Written::Unparsed(_) => None,
        };
        found.expect("a message")
    }

    fn unparsed(bytes: &[u8]) -> Unparsed {
        let found = match read(bytes) {
            Written::Unparsed(u) => Some(u),
            Written::Nothing | Written::Message(_) | Written::Event(_) => None,
        };
        found.expect("an unparsed line")
    }

    #[test]
    fn a_message_has_the_role_of_whose_words_it_holds() {
        let result = r#"[{"type":"tool_result","content":"x"}]"#;
        let text = r#"[{"type":"text","text":"x"}]"#;
        for (line, role) in [
            (
                r#"{"type":"assistant","message":{"content":[]}}"#.to_string(),
                "assistant",
            ),
            (
                format!(r#"{{"type":"assistant","message":{{"content":{result}}}}}"#),
                "assistant",
            ),
            (
                r#"{"type":"user","origin":{"kind":"human"},"message":{"content":"x"}}"#
                    .to_string(),
                "user",
            ),
            (
                format!(
                    r#"{{"type":"user","origin":{{"kind":"human"}},"message":{{"content":{result}}}}}"#
                ),
                "user",
            ),
            (
                format!(r#"{{"type":"user","message":{{"content":{result}}}}}"#),
                "tool",
            ),
            (
                format!(r#"{{"type":"user","message":{{"content":{text}}}}}"#),
                "system",
            ),
            (
                r#"{"type":"user","origin":{"kind":"task"},"message":{"content":"x"}}"#.to_string(),
                "system",
            ),
            (r#"{"type":"user"}"#.to_string(), "system"),
        ] {
            assert_eq!(message(&line).role, role, "{line}");
        }
    }

    #[test]
    fn the_content_is_every_text_there_is_in_order_and_no_other_block() {
        let list = r#"{"type":"user","message":{"content":[
            {"type":"text","text":"one"},
            {"type":"thinking","thinking":"not this"},
            {"type":"tool_result","content":"two"},
            {"type":"tool_result","content":[{"type":"text","text":"not this"}]},
            {"type":"text","text":""},
            {"type":"text"},
            {"type":"text","text":"three"}]}}"#;
        assert_eq!(message(list).content, "one\ntwo\n\nthree");
        let said = |content: &str| {
            message(&format!(
                r#"{{"type":"assistant","message":{{"content":{content}}}}}"#
            ))
            .content
        };
        assert_eq!(said(r#""as it is\n""#), "as it is\n");
        assert_eq!(said("null"), "");
        assert_eq!(said("[7]"), "");
        assert_eq!(message(r#"{"type":"assistant"}"#).content, "");
    }

    #[test]
    fn a_message_keeps_its_text_as_read_and_its_time_when_that_is_one() {
        let line =
            "{\"type\":\"assistant\",\"timestamp\":\"2026-12-21T10:00:00.5-04:00\",\"a\":null}\r";
        let m = message(line);
        assert_eq!(m.text, line, "the carriage return too");
        assert_eq!(m.object.get("a"), Some(&Json::Null));
        let at = m.emitted_at.map(|t| t.to_rfc3339());
        assert_eq!(at.as_deref(), Some("2026-12-21T14:00:00.500+00:00"));
        for none in [r#""yesterday""#, "7", "null"] {
            let line = format!(r#"{{"type":"assistant","timestamp":{none}}}"#);
            assert_eq!(message(&line).emitted_at, None, "{none}");
        }
    }

    #[test]
    fn any_other_object_is_an_event_of_its_own_type_or_of_none() {
        for (line, kind) in [
            (r#"{"type":"system","subtype":"x"}"#, "system"),
            (r#"{"type":"User"}"#, "User"),
            (r#"{"type":7}"#, ""),
            (r#"{"sessionId":"s"}"#, ""),
            ("{}", ""),
        ] {
            let found = match read(line.as_bytes()) {
                Written::Event(event) => Some(event),
                Written::Nothing | Written::Message(_) | Written::Unparsed(_) => None,
            };
            let event = found.expect(line);
            assert_eq!((event.kind.as_str(), event.text.as_str()), (kind, line));
        }
    }

    #[test]
    fn a_line_that_is_not_a_json_object_is_unparsed_and_held_whole() {
        for line in ["not json {", "[1,2]", "\"a string\"", "7"] {
            let whole = Unparsed {
                text: line.to_string(),
                lossy: false,
            };
            assert_eq!(unparsed(line.as_bytes()), whole);
        }
        let bad = unparsed(b"{\"a\":\"\xff\xfe\"}");
        assert!(bad.lossy, "a line that is not valid UTF-8 is marked lossy");
        assert_eq!(bad.text, "{\"a\":\"\u{FFFD}\u{FFFD}\"}");
    }

    #[test]
    fn a_line_of_white_space_only_is_nothing() {
        for line in ["", " ", "\t \r"] {
            assert_eq!(read(line.as_bytes()), Written::Nothing, "{line:?}");
        }
    }
}
