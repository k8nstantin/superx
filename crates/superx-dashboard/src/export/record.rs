//! What a message holds beside its content: every field of its line, so that
//! nothing of a line is missing from the file, whatever an agent records next.

use serde_json::{Map, Value as Json};

use super::pieces::{beyond, Piece};

/// The fields that hold what a call was given or what it gave once more: they
/// are kept, cut or left out as the choice for tools says.
const TOOLS: [&str; 5] = [
    "wireToolInputs",
    "toolUseResult",
    "toolResultForClaude",
    "toolResultParts",
    "mcpMeta",
];

/// Every field of the line of a message but its content: what its tools were
/// given and gave each by its name, all others together.
pub(super) fn beside(line: &Json) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut record = Map::new();
    for (key, held) in line.as_object().into_iter().flatten() {
        if TOOLS.contains(&key.as_str()) {
            pieces.push(Piece::Tool {
                label: key.clone(),
                json: held.clone(),
            });
        } else if key == "message" {
            let rest = beyond(held, &["content"]);
            record.extend(rest.map(|rest| (key.clone(), rest)));
        } else {
            record.insert(key.clone(), held.clone());
        }
    }
    if !record.is_empty() {
        pieces.push(Piece::Record(Json::Object(record)));
    }
    pieces
}

#[cfg(test)]
#[path = "../tests/export/record.rs"]
mod tests;
