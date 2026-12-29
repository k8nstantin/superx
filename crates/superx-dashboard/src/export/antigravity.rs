//! The pieces of a line of Antigravity.

use serde_json::Value as Json;

use super::pieces::{among, beyond, text_at, Given, Piece, Pieces};

/// The fields that stamp a line: they stand together at its end.
const STAMPS: [&str; 3] = ["type", "created_at", "model"];

/// Its thinking, its text or what a call gave, its calls, and every other
/// field.
pub(super) fn line(line: &Json) -> Vec<Piece> {
    let mut pieces = Pieces::default();
    let mut known = STAMPS.to_vec();
    if let Some(held) = line.get("thinking").filter(|held| !held.is_null()) {
        known.push("thinking");
        let text = held.as_str().map(ToString::to_string);
        let text = text.unwrap_or_else(|| held.to_string());
        pieces.0.push(Piece::Thinking(text));
    }
    let content = text_at(line, "content").filter(|text| !text.is_empty());
    known.extend(content.is_some().then_some("content"));
    if text_at(line, "type").as_deref() == Some("GENERIC") {
        let has_failed = text_at(line, "status").as_deref() == Some("ERROR");
        pieces.0.push(Piece::Result {
            name: None,
            id: None,
            is_error: has_failed.then_some(true),
            more: None,
            parts: content.into_iter().map(Given::Text).collect(),
        });
    } else {
        pieces.0.extend(content.map(Piece::Text));
    }
    let calls = line.get("tool_calls").and_then(Json::as_array);
    if let Some(calls) = calls.filter(|calls| !calls.is_empty()) {
        known.push("tool_calls");
        pieces.0.extend(calls.iter().map(call));
    }
    pieces.other("fields", beyond(line, &known));
    pieces.0.extend(among(line, &STAMPS));
    pieces.0
}

fn call(call: &Json) -> Piece {
    let (name, id) = (text_at(call, "name"), text_at(call, "id"));
    let mut known = vec!["args"];
    known.extend(name.is_some().then_some("name"));
    known.extend(id.is_some().then_some("id"));
    Piece::Call {
        name: name.unwrap_or_else(|| "tool".to_string()),
        id,
        more: beyond(call, &known),
        input: call.get("args").cloned().unwrap_or(Json::Null),
    }
}

#[cfg(test)]
#[path = "../tests/export/antigravity.rs"]
mod tests;
