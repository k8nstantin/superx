//! What a line holds, piece by piece, in the order it was written. What has no
//! name here is kept as its JSON: nothing of a line is lost to its shape.
//!
//! Written from `Piece`, `claude_block` and `line_pieces` of
//! crates/superx-mod-ui/src/export.rs on 2026-12-28.

use std::collections::HashMap;

use serde_json::{Map, Value as Json};

use super::words::{grouped, took};

/// The fields that link and stamp a line and say nothing of what happened:
/// they stand together at its end.
const LINKS: [&str; 16] = [
    "type",
    "uuid",
    "parentUuid",
    "logicalParentUuid",
    "sessionId",
    "session_id",
    "timestamp",
    "version",
    "userType",
    "isSidechain",
    "isMeta",
    "entrypoint",
    "slug",
    "cwd",
    "gitBranch",
    "leafUuid",
];

/// One piece of a line.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Piece {
    /// Text, as the agent or the operator wrote it.
    Text(String),
    /// The model's thinking.
    Thinking(String),
    /// A call and its whole input.
    Call {
        name: String,
        id: Option<String>,
        more: Option<Json>,
        input: Json,
    },
    /// What a call gave.
    Result {
        name: Option<String>,
        id: Option<String>,
        /// None when the line does not say.
        is_error: Option<bool>,
        more: Option<Json>,
        parts: Vec<Given>,
    },
    /// A fact of one line: a picture, another model.
    Note(String),
    /// A text the program holds, written as it is, fenced.
    Verbatim(String),
    /// What has no name here, whole.
    Other { label: String, json: Json },
    /// What a call was given or gave, as the program keeps it for itself.
    Tool { label: String, json: Json },
    /// What a file beside the conversation held; bytes in base64.
    File { text: String, is_text: bool },
    /// The other fields of a line, on one line at its end.
    Record(Json),
}

/// One part of what a call gave.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Given {
    Text(String),
    Note(String),
    Json(Json),
}

/// The names of the calls so far, by their ids: a result names its call.
pub(super) type Calls = HashMap<String, String>;

pub(super) fn text_at(json: &Json, key: &str) -> Option<String> {
    Some(json.get(key)?.as_str()?.to_string())
}

/// The fields of `json` beyond `known`; of what is no object, itself.
pub(super) fn beyond(json: &Json, known: &[&str]) -> Option<Json> {
    let Some(fields) = json.as_object() else {
        return Some(json.clone());
    };
    let rest = fields
        .iter()
        .filter(|(key, _)| !known.contains(&key.as_str()));
    let rest: Map<String, Json> = rest.map(|(k, v)| (k.clone(), v.clone())).collect();
    (!rest.is_empty()).then_some(Json::Object(rest))
}

/// Those of the fields of `json` that `names` has.
pub(super) fn among(json: &Json, names: &[&str]) -> Option<Piece> {
    let held = names
        .iter()
        .filter_map(|name| Some(((*name).to_string(), json.get(*name)?.clone())));
    let held: Map<String, Json> = held.collect();
    (!held.is_empty()).then_some(Piece::Record(Json::Object(held)))
}

/// A picture by its type and size; its bytes are written after it.
fn picture(block: &Json) -> String {
    let source = block.get("source");
    let named = source.and_then(|source| text_at(source, "media_type"));
    let media = named.unwrap_or_else(|| "image".to_string());
    if let Some(data) = source.and_then(|source| source.get("data")?.as_str()) {
        let pad = data.bytes().rev().take_while(|byte| *byte == b'=').count();
        let bytes = (data.len() / 4 * 3).saturating_sub(pad);
        return format!("image · {media} · {} bytes", grouped(crate::len64(bytes)));
    }
    match source.and_then(|source| text_at(source, "url")) {
        Some(url) => format!("image · {url}"),
        None => format!("image · {media}"),
    }
}

/// The pieces of a line, as they are taken from it.
#[derive(Debug, Default)]
pub(super) struct Pieces(pub(super) Vec<Piece>);

impl Pieces {
    pub(super) fn other(&mut self, label: impl Into<String>, json: Option<Json>) {
        let label = label.into();
        self.0.extend(json.map(|json| Piece::Other { label, json }));
    }

    /// The content of a message of Claude Code: a text, or blocks.
    pub(super) fn content(&mut self, content: &Json, calls: &mut Calls) {
        match (content.as_str(), content.as_array()) {
            (Some(text), _) if !text.is_empty() => self.0.push(Piece::Text(text.to_string())),
            (_, Some(blocks)) if !blocks.is_empty() => {
                blocks.iter().for_each(|block| self.block(block, calls));
            }
            _ => self.other("content", Some(content.clone())),
        }
    }

    fn block(&mut self, block: &Json, calls: &mut Calls) {
        let kind = text_at(block, "type").unwrap_or_else(|| "block".to_string());
        match kind.as_str() {
            "text" => self.said(block, "text", Piece::Text),
            "thinking" => self.said(block, "thinking", Piece::Thinking),
            "tool_use" => self.call(block, calls),
            "tool_result" => self.result(block, calls),
            "image" => {
                self.0.push(Piece::Note(picture(block)));
                self.other(kind, Some(block.clone()));
            }
            "fallback" => self.fallback(block),
            _ => self.other(kind, Some(block.clone())),
        }
    }

    /// The text of a block that is little else; a block without it, whole.
    fn said(&mut self, block: &Json, key: &str, as_piece: impl Fn(String) -> Piece) {
        let text = text_at(block, key);
        // An empty text would leave no trace; that of a thought is said.
        let Some(text) = text.filter(|text| !text.is_empty() || key == "thinking") else {
            return self.other(key, Some(block.clone()));
        };
        self.0.push(as_piece(text));
        self.other(format!("{key} details"), beyond(block, &["type", key]));
    }

    fn call(&mut self, block: &Json, calls: &mut Calls) {
        let name = text_at(block, "name");
        let id = text_at(block, "id");
        let mut known = vec!["type", "input"];
        known.extend(name.is_some().then_some("name"));
        known.extend(id.is_some().then_some("id"));
        let name = name.unwrap_or_else(|| "tool".to_string());
        if let Some(id) = &id {
            calls.insert(id.clone(), name.clone());
        }
        self.0.push(Piece::Call {
            name,
            id,
            more: beyond(block, &known),
            input: block.get("input").cloned().unwrap_or(Json::Null),
        });
    }

    fn result(&mut self, block: &Json, calls: &Calls) {
        let id = text_at(block, "tool_use_id");
        let is_error = block.get("is_error").and_then(Json::as_bool);
        let mut known = vec!["type", "content"];
        known.extend(id.is_some().then_some("tool_use_id"));
        known.extend(is_error.is_some().then_some("is_error"));
        self.0.push(Piece::Result {
            name: id.as_ref().and_then(|id| calls.get(id).cloned()),
            id,
            is_error,
            more: beyond(block, &known),
            parts: block.get("content").map_or_else(Vec::new, given),
        });
    }

    /// Another model took over.
    fn fallback(&mut self, block: &Json) {
        let model = |key: &str| text_at(block.get(key)?, "model");
        let (Some(from), Some(to)) = (model("from"), model("to")) else {
            return self.other("fallback", Some(block.clone()));
        };
        let note = format!("model fallback · {from} → {to}");
        self.0.push(Piece::Note(note));
        self.other("fallback details", beyond(block, &["type", "from", "to"]));
        for key in ["from", "to"] {
            let more = block.get(key).and_then(|held| beyond(held, &["model"]));
            self.other(format!("fallback {key}"), more);
        }
    }
}

/// What a call gave: a text, or a list of texts, pictures and names of tools.
fn given(content: &Json) -> Vec<Given> {
    if let Some(text) = content.as_str() {
        return vec![Given::Text(text.to_string())];
    }
    if content.is_null() {
        return Vec::new();
    }
    let Some(items) = content.as_array() else {
        return vec![Given::Json(content.clone())];
    };
    items.iter().flat_map(given_item).collect()
}

/// One of them; what is more than its text, or has none, whole.
fn given_item(item: &Json) -> Vec<Given> {
    let only = |key| text_at(item, key).filter(|_| beyond(item, &["type", key]).is_none());
    let known = match text_at(item, "type").as_deref() {
        Some("text") => only("text").map(Given::Text),
        Some("image") => {
            return vec![Given::Note(picture(item)), Given::Json(item.clone())];
        }
        Some("tool_reference") => {
            only("tool_name").map(|name| Given::Note(format!("tool reference · {name}")))
        }
        _ => None,
    };
    vec![known.unwrap_or_else(|| Given::Json(item.clone()))]
}

/// A line of Claude Code that is no message, as it is taken apart: what its
/// pieces do not hold yet is still among its fields.
struct Line<'j> {
    json: &'j Json,
    known: Vec<&'static str>,
    heading: String,
    pieces: Pieces,
}

impl<'j> Line<'j> {
    fn take(&mut self, key: &'static str) -> Option<&'j Json> {
        let held = self.json.get(key)?;
        self.known.push(key);
        Some(held)
    }

    fn take_text(&mut self, key: &'static str) -> Option<&'j str> {
        let text = self
            .json
            .get(key)?
            .as_str()
            .filter(|text| !text.is_empty())?;
        self.known.push(key);
        Some(text)
    }

    fn head(&mut self, more: &str) {
        self.heading.push_str(" · ");
        self.heading.push_str(more);
    }

    /// What was sent beside a turn: as the model was given it, then as the
    /// program recorded it.
    fn attachment(&mut self, calls: &mut Calls) {
        let Some(sent) = self.take("attachment") else {
            return;
        };
        let kind = sent.get("type").and_then(Json::as_str);
        if let Some(kind) = kind {
            self.head(kind);
        }
        if let Some(rendered) = self.take("rendered") {
            self.rendered(rendered, calls);
        }
        let known: &[&str] = if kind.is_some() { &["type"] } else { &[] };
        self.pieces.other("as recorded", beyond(sent, known));
        if let Some(role) = self.take_text("renderedRole") {
            self.head(&format!("sent as {role}"));
        }
    }

    fn rendered(&mut self, rendered: &Json, calls: &mut Calls) {
        let Some(parts) = rendered.as_array() else {
            return self.pieces.other("rendered", Some(rendered.clone()));
        };
        for part in parts {
            if let Some(content) = part.get("content") {
                self.pieces.content(content, calls);
            }
            self.pieces.other("rendered", beyond(part, &["content"]));
        }
    }

    /// A line the program says something of itself in.
    fn system(&mut self, calls: &mut Calls) {
        if let Some(subtype) = self.take_text("subtype") {
            self.head(subtype);
        }
        // Said in words, which round it: the field itself is written too.
        if let Some(ms) = self.json.get("durationMs").and_then(Json::as_u64) {
            let note = format!("the turn took {}", took(ms));
            self.pieces.0.push(Piece::Note(note));
        }
        if let Some(n) = self.take_number("messageCount") {
            let note = crate::say::many(n, "message", "messages");
            self.pieces.0.push(Piece::Note(note));
        }
        self.text(calls);
    }

    fn take_number(&mut self, key: &'static str) -> Option<u64> {
        let number = self.json.get(key)?.as_u64()?;
        self.known.push(key);
        Some(number)
    }

    fn text(&mut self, calls: &mut Calls) {
        if let Some(content) = self.take("content") {
            self.pieces.content(content, calls);
        }
    }

    /// The system prompt and the tools a request was sent with.
    fn shape(&mut self) {
        if let Some(hash) = self.take_text("shapeHash") {
            self.pieces.0.push(Piece::Note(format!("shape {hash}")));
        }
        let Some(shape) = self.take("shape") else {
            return;
        };
        let list = |key: &str| shape.get(key).and_then(Json::as_array);
        let (system, tools) = (list("system"), list("tools"));
        for block in system.into_iter().flatten() {
            let text = text_at(block, "text");
            let is_text = block.get("type").and_then(Json::as_str) == Some("text");
            let known: &[&str] = match (&text, is_text) {
                (Some(_), true) => &["type", "text"],
                (Some(_), false) => &["text"],
                (None, _) => &[],
            };
            self.pieces.0.extend(text.map(Piece::Text));
            self.pieces
                .other("system prompt block", beyond(block, known));
        }
        for tool in tools.into_iter().flatten() {
            self.tool(tool);
        }
        let lists = [("system", system), ("tools", tools)];
        let known = lists.iter().filter(|(_, list)| list.is_some());
        let known: Vec<&str> = known.map(|(key, _)| *key).collect();
        self.pieces.other("shape", beyond(shape, &known));
    }

    fn tool(&mut self, tool: &Json) {
        let own = text_at(tool, "name");
        let mut known = Vec::from_iter(own.is_some().then_some("name"));
        let name = own.unwrap_or_else(|| "a tool with no name".to_string());
        self.pieces.0.push(Piece::Note(format!("tool {name}")));
        if let Some(description) = text_at(tool, "description") {
            known.push("description");
            self.pieces.0.push(Piece::Text(description));
        }
        let definition = beyond(tool, &known);
        self.pieces.other(format!("{name}: definition"), definition);
    }

    /// One message as it was sent with a request.
    fn sent(&mut self, calls: &mut Calls) {
        if let Some(hash) = self.take_text("hash") {
            self.pieces.0.push(Piece::Note(format!("blob {hash}")));
        }
        let Some(message) = self.take("message") else {
            return;
        };
        let mut known = vec!["content"];
        if let Some(role) = message.get("role").and_then(Json::as_str) {
            known.push("role");
            self.head(role);
        }
        if let Some(content) = message.get("content") {
            self.pieces.content(content, calls);
        }
        self.pieces.other("message", beyond(message, &known));
    }
}

/// The heading and the pieces of a line of Claude Code that is no message.
pub(super) fn line(kind: &str, json: &Json, calls: &mut Calls) -> (String, Vec<Piece>) {
    let heading = match kind {
        "api-request-shape" => "system prompt and tools",
        "api-request-blob" => "context sent",
        "api-request" => "request sent",
        other => other,
    };
    let mut line = Line {
        json,
        known: LINKS.to_vec(),
        heading: heading.to_string(),
        pieces: Pieces::default(),
    };
    match kind {
        "api-request-shape" => line.shape(),
        "api-request-blob" => line.sent(calls),
        "api-request" => {
            if let Some(source) = line.take_text("querySource") {
                line.head(source);
            }
            if let Some(model) = json.pointer("/params/model").and_then(Json::as_str) {
                line.head(model);
            }
        }
        "attachment" => line.attachment(calls),
        "system" => line.system(calls),
        _ => line.text(calls),
    }
    let rest = beyond(json, &line.known);
    line.pieces.other("fields", rest);
    line.pieces.0.extend(among(json, &LINKS));
    // The program's own headings and tags stay its own.
    let as_it_is = |piece| match piece {
        Piece::Text(text) | Piece::Verbatim(text) => Piece::Verbatim(text),
        other @ (Piece::Thinking(_)
        | Piece::Call { .. }
        | Piece::Result { .. }
        | Piece::Note(_)
        | Piece::Other { .. }
        | Piece::Tool { .. }
        | Piece::File { .. }
        | Piece::Record(_)) => other,
    };
    let pieces = line.pieces.0.into_iter().map(as_it_is).collect();
    (line.heading, pieces)
}

#[cfg(test)]
#[path = "../tests/export/pieces.rs"]
mod tests;
