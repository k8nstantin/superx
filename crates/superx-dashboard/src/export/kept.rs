//! The pieces of what is kept beside a conversation and is no line of it: a
//! file of the agent, a note of the capture.

use serde_json::Value as Json;

use super::pieces::Piece;
use crate::instead::{beside_content, is_note, Kept, FILE};

/// The heading and the pieces of such a row; none of a line of the agent.
pub(super) fn kept(kind: &str, json: &Json) -> Option<(String, Vec<Piece>)> {
    if is_note(kind) {
        let label = "the capture says".to_string();
        let json = json.clone();
        return Some((kind.to_string(), vec![Piece::Other { label, json }]));
    }
    let file = Kept::of(json).filter(|_| kind == FILE)?;
    let pieces = vec![
        Piece::File {
            text: file.content.to_string(),
            is_text: file.is_text,
        },
        Piece::Record(beside_content(json)),
    ];
    Some((format!("file · {}", file.path), pieces))
}

#[cfg(test)]
#[path = "../tests/export/kept.rs"]
mod tests;
