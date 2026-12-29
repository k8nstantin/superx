//! What a row without a text holds, as the text of a line, so that every page,
//! the search and the export have it like any other line: a file an agent
//! keeps beside a transcript, a note of the capture, and of a row written
//! before texts were kept, the parsed copy of its line.
//!
//! The fields are those of `specs/adapters/contract.xml`.

use base64::prelude::{Engine as _, BASE64_STANDARD};
use superx_jeffe::value::{Object, Value};
use superx_jeffe::{LineHead, LineText};

use crate::batches::TRANSCRIPT_EVENT;

/// The kind of a file kept beside a transcript.
pub const FILE: &str = "file";
/// The event of a try to capture that failed.
pub const CAPTURE_ERROR: &str = "capture_error";
/// The kinds of the notes the capture makes of a transcript.
const NOTES: [&str; 3] = [CAPTURE_ERROR, "transcript_replaced", "transcript_moved"];

/// The parsed copy of an event's line, or what is kept of a file.
const LINE: &str = "line";
/// The parsed copy of a message's line.
const RAW: &str = "raw";
/// What a file held: a text, or bytes.
const CONTENT: &str = "content";
/// What bytes are written as, by its name.
const BASE64: &str = "base64";

/// Whether the capture wrote a line of this kind itself.
#[must_use]
pub fn is_note(kind: &str) -> bool {
    NOTES.contains(&kind)
}

/// The kind of a line: what the event says, else the event's own name; none of
/// a message, and of a captured line that says none.
#[must_use]
pub fn kind_of<'r>(event: Option<&'r str>, kind: Option<&'r str>) -> Option<&'r str> {
    kind.or(event.filter(|event| *event != TRANSCRIPT_EVENT))
}

/// The kind of the line of this row.
#[must_use]
pub fn kind_of_head(head: &LineHead) -> Option<&str> {
    kind_of(head.event.as_deref(), head.kind.as_deref())
}

/// `line` with its kind, and with what it holds instead of a text as its text.
/// Computation: a file can be many megabytes.
#[must_use]
pub fn with_text(line: LineText) -> LineText {
    let kind = kind_of(line.event.as_deref(), line.kind.as_deref()).map(ToString::to_string);
    let text = match (line.text, line.instead) {
        (Some(text), _) => Some(text),
        (None, instead) => instead.map(|held| written(held, kind.as_deref())),
    };
    LineText {
        kind,
        text,
        instead: None,
        ..line
    }
}

fn written(held: Value, kind: Option<&str>) -> String {
    let Value::Object(mut held) = held else {
        return held.into_json_value().to_string();
    };
    if kind == Some(FILE) {
        held = readable(held);
    } else {
        let copy = if kind.is_none() && held.contains_key(RAW) {
            RAW
        } else {
            LINE
        };
        if let Some(Value::Object(line)) = held.get_mut(copy) {
            held = std::mem::take(line);
        }
    }
    Value::Object(held).into_json_value().to_string()
}

/// A file whose bytes, when it is no text, are in base64.
fn readable(mut held: Object) -> Object {
    if let Some(Value::Object(mut file)) = held.remove(LINE) {
        if let Some(Value::Bytes(bytes)) = file.get(CONTENT) {
            let mut coded = Object::new();
            coded.insert(BASE64, BASE64_STANDARD.encode(bytes.as_ref()));
            file.insert(CONTENT, coded);
        }
        held.insert(LINE, file);
    }
    held
}

/// A file kept beside a transcript, taken from the text of its line.
pub struct Kept<'j> {
    /// Its path, from its project's folder.
    pub path: &'j str,
    /// What it held; bytes in base64.
    pub content: &'j str,
    /// Whether it is a text.
    pub is_text: bool,
}

impl<'j> Kept<'j> {
    /// None when the line is not of the form such a file has.
    #[must_use]
    pub fn of(json: &'j serde_json::Value) -> Option<Self> {
        let file = json.get(LINE)?;
        let content = file.get(CONTENT)?;
        let bytes = content.get(BASE64);
        Some(Self {
            path: file.get("path")?.as_str()?,
            content: bytes.unwrap_or(content).as_str()?,
            is_text: bytes.is_none(),
        })
    }
}

/// Every field of the line of such a file but what it held.
#[must_use]
pub fn beside_content(json: &serde_json::Value) -> serde_json::Value {
    let mut rest = json.clone();
    if let Some(file) = rest.get_mut(LINE).and_then(|file| file.as_object_mut()) {
        file.remove(CONTENT);
    }
    rest
}

#[cfg(test)]
#[path = "tests/instead.rs"]
mod tests;
