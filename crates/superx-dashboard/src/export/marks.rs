//! What a line records beside its pieces: where the agent worked, how its call
//! was allowed, and the request to the model it is of.
//!
//! Written from `Context`, `permission_of`, `Request` and `tokens_line` of
//! crates/superx-mod-ui/src/export.rs on 2026-12-28.

use serde_json::Value as Json;

use super::pieces::beyond;
use super::words::{grouped, spaced};

/// The counters of a request, and how each is said.
const COUNTERS: [(&str, &str); 4] = [
    ("input_tokens", "in"),
    ("cache_creation_input_tokens", "cache write"),
    ("cache_read_input_tokens", "cache read"),
    ("output_tokens", "out"),
];

fn text(held: Option<&Json>) -> Option<String> {
    let text = held?.as_str().filter(|text| !text.is_empty())?;
    Some(text.to_string())
}

/// Where the agent worked: its folder, and the branch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) folder: Option<String>,
    pub(super) branch: Option<String>,
}

impl Place {
    pub(super) fn of(line: &Json) -> Self {
        Self {
            folder: text(line.get("cwd")),
            branch: text(line.get("gitBranch")),
        }
    }
}

/// The model of a reply and the effort asked of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Mind {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
}

impl Mind {
    pub(super) fn of(line: &Json) -> Self {
        let own = text(line.pointer("/message/model"));
        Self {
            model: own.or_else(|| text(line.get("model"))),
            effort: text(line.get("effort")),
        }
    }
}

/// How long a thinking block took, and how a call was allowed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Beside {
    pub(super) thought_ms: Option<u64>,
    pub(super) permission: Option<String>,
}

impl Beside {
    pub(super) fn of(line: &Json) -> Self {
        Self {
            thought_ms: line.get("thinkingDurationMs").and_then(Json::as_u64),
            permission: permission(line),
        }
    }
}

/// How a call was allowed or refused: the decision and all that is said of it,
/// the request to the classifier, and the kind of refusal.
fn permission(line: &Json) -> Option<String> {
    let mut said = line
        .get("permissionDecision")
        .map_or_else(Vec::new, decision);
    let request = text(line.pointer("/serverClassifierContext/request"));
    said.extend(request.map(|request| format!("classifier request {request}")));
    let kind = text(line.get("toolDenialKind"));
    said.extend(kind.map(|kind| format!("denied as {kind}")));
    (!said.is_empty()).then(|| said.join(" · "))
}

fn decision(decision: &Json) -> Vec<String> {
    let Some(fields) = decision.as_object() else {
        return vec![decision.to_string()];
    };
    let own = |json: &Json| {
        json.as_str()
            .map_or_else(|| json.to_string(), str::to_string)
    };
    let first = fields.get("decision").map(own);
    let others = fields.iter().filter(|(key, _)| *key != "decision");
    let others = others.map(|(key, value)| format!("{} {}", spaced(key), own(value)));
    first.into_iter().chain(others).collect()
}

/// One request to the model. A reply is written as several lines, each with
/// the request's counters as they stood: they are said once, when its last
/// line has gone by.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    pub(super) id: String,
    pub(super) mind: Mind,
    /// The model that was asked for, when another answered.
    pub(super) wanted: Option<String>,
    pub(super) usage: Option<Json>,
}

impl Asked {
    pub(super) fn of(line: &Json) -> Option<Self> {
        let own = text(line.get("requestId"));
        let id = own.or_else(|| text(line.pointer("/message/id")))?;
        let mind = Mind::of(line);
        let wanted = text(line.get("requestedModel")).filter(|w| Some(w) != mind.model.as_ref());
        Some(Self {
            id,
            wanted,
            usage: line.pointer("/message/usage").cloned(),
            mind,
        })
    }

    /// `request ID · MODEL · effort E · tokens: …`, each name as `code` writes
    /// it.
    pub(super) fn said(&self, code: impl Fn(&str) -> String) -> String {
        let mut said = vec![format!("request {}", code(&self.id))];
        if let Some(model) = &self.mind.model {
            let wanted = self.wanted.as_ref();
            let wanted = wanted.map(|wanted| format!(" (asked for {})", code(wanted)));
            said.push(code(model) + wanted.as_deref().unwrap_or(""));
        }
        let effort = self.mind.effort.as_ref();
        said.extend(effort.map(|effort| format!("effort {effort}")));
        let tokens = self.usage.as_ref().map(tokens);
        let tokens = tokens.filter(|tokens| !tokens.is_empty());
        said.extend(tokens.map(|tokens| format!("tokens: {tokens}")));
        said.join(" · ")
    }
}

/// The counters in words; one that has no name here as it is recorded.
fn tokens(usage: &Json) -> String {
    let mut known = Vec::new();
    let mut said = Vec::new();
    for (key, name) in COUNTERS {
        if let Some(n) = usage.get(key).and_then(Json::as_u64) {
            said.push(format!("{} {name}", grouped(n)));
            known.push(key);
        }
    }
    let details = usage.get("output_tokens_details");
    let thinking = details.and_then(|details| details.get("thinking_tokens")?.as_u64());
    if let (Some(details), Some(n)) = (details, thinking) {
        said.push(format!("{} of them thinking", grouped(n)));
        if beyond(details, &["thinking_tokens"]).is_none() {
            known.push("output_tokens_details");
        }
    }
    said.extend(beyond(usage, &known).map(|rest| rest.to_string()));
    said.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_says_its_models_its_effort_and_every_counter() {
        let line = json!({ "requestId": "q1", "requestedModel": "m-2", "effort": "high",
            "message": { "id": "r1", "model": "m-1", "usage": { "input_tokens": 1200,
                "output_tokens": 30, "output_tokens_details": { "thinking_tokens": 9 },
                "service_tier": "standard" } } });
        let said = Asked::of(&line).unwrap().said(|name| format!("<{name}>"));
        let tokens = "1,200 in · 30 out · 9 of them thinking · {\"service_tier\":\"standard\"}";
        let whole =
            format!("request <q1> · <m-1> (asked for <m-2>) · effort high · tokens: {tokens}");
        assert_eq!(said, whole);
        assert_eq!(Asked::of(&json!({ "type": "user", "message": {} })), None);
    }

    #[test]
    fn how_a_call_was_allowed_is_said_with_all_that_is_known_of_it() {
        let line = json!({ "toolDenialKind": "user-rejected",
            "permissionDecision": { "decision": "deny", "reasonType": "rule", "n": 2 } });
        let said = Beside::of(&line).permission.unwrap();
        assert_eq!(
            said,
            "deny · n 2 · reason type rule · denied as user-rejected"
        );
        assert_eq!(Beside::of(&json!({})), Beside::default());
    }
}
