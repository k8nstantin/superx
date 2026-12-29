//! The fields of messages that the file does not hold, counted by name, so
//! that it says itself what it leaves out, whatever an agent records next.

use std::collections::BTreeMap;

use serde_json::Value as Json;

use super::pieces::LINKS;
use super::words::grouped;

/// The fields of a line that is a message which the file holds, or names at
/// its top as not written.
const LINE: [&str; 12] = [
    "message",
    "agentId",
    "effort",
    "model",
    "requestId",
    "requestedModel",
    "thinkingDurationMs",
    "permissionDecision",
    "serverClassifierContext",
    "toolDenialKind",
    "toolUseResult",
    "thoughtSignature",
];
/// The same of its message.
const MESSAGE: [&str; 6] = ["content", "id", "model", "role", "type", "usage"];
/// The same of what the classifier was asked with.
const CLASSIFIER: [&str; 1] = ["request"];

/// How many lines had each field that is not written.
#[derive(Debug, Default)]
pub(super) struct Unwritten(BTreeMap<String, u64>);

impl Unwritten {
    /// Counts those of one message of Claude Code.
    pub(super) fn add(&mut self, line: &Json) {
        self.of(Some(line), "", &[&LINKS, &LINE]);
        self.of(line.get("message"), "message.", &[&MESSAGE]);
        let classifier = "serverClassifierContext";
        self.of(
            line.get(classifier),
            &format!("{classifier}."),
            &[&CLASSIFIER],
        );
    }

    fn of(&mut self, holder: Option<&Json>, within: &str, held: &[&[&str]]) {
        let fields = holder.and_then(Json::as_object);
        for key in fields.into_iter().flat_map(|fields| fields.keys()) {
            if !held.iter().any(|names| names.contains(&key.as_str())) {
                *self.0.entry(format!("{within}{key}")).or_insert(0) += 1;
            }
        }
    }

    /// `80 toolRefusal, 3 error`, each name as `code` writes it; none when
    /// every field was written.
    pub(super) fn said(&self, code: impl Fn(&str) -> String) -> Option<String> {
        let each = self.0.iter();
        let each: Vec<_> = each
            .map(|(name, n)| format!("{} {}", grouped(*n), code(name)))
            .collect();
        (!each.is_empty()).then(|| each.join(", "))
    }
}

#[cfg(test)]
#[path = "../tests/export/unwritten.rs"]
mod tests;
