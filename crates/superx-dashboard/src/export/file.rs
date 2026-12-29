//! The file as it is written: its head, each line, and its last line, which
//! counts what it holds.
//!
//! Written from `Writer` of crates/superx-mod-ui/src/export.rs on 2026-12-28.
//! It differs where the export has to hold every row: a line that says what
//! one before it said is written again, not named as unchanged.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value as Json;
use superx_jeffe::LineText;

use super::forms::Writing;
use super::marks::{Asked, Beside, Mind, Place};
use super::pieces::{line, Calls, Piece, Pieces};
use super::unwritten::Unwritten;
use super::words::code;
use super::{Choices, Form, Include, Tools};
use crate::facts::SessionName;
use crate::find::parts;
use crate::params::Refusal;
use crate::places;
use crate::say::{count, many, Clock};

/// The words a file that is whole ends with. The page keeps no other file.
const END: &str = "end of export";
/// The words the last line of any other begins with.
const NOT_WHOLE: &str = "export not whole";
/// The words the fields that are not written are named after.
const UNWRITTEN: &str = "fields of messages not written";
/// The line of Claude Code that begins a request.
const REQUESTS: [&str; 3] = ["api-request-shape", "api-request-blob", "api-request"];

/// What is known of the session before its lines are read.
#[derive(Debug, Clone)]
pub(super) struct About {
    /// Its name.
    pub(super) session: SessionName,
    /// When its first line was written, and its last, of those exported.
    pub(super) span: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Said when it began before what is held.
    pub(super) begins: Option<String>,
    /// How far the first read is, of 1, while it goes on.
    pub(super) first_read: Option<f64>,
    /// How many of its rows are of kinds that were not asked for.
    pub(super) other_kinds: u64,
}

/// What was left out, and why.
#[derive(Debug, Clone, Copy, Default)]
struct LeftOut {
    without_text: u64,
    not_given: u64,
    without_words: u64,
}

/// The file: what was seen on the way, and what is not sent yet.
pub(super) struct File {
    choices: Choices,
    about: About,
    clock: Clock,
    refusals: Vec<Refusal>,
    tool_lines: usize,
    out: String,
    calls: Calls,
    mind: Mind,
    place: Place,
    asked: Option<Asked>,
    /// The lines that are messages, by who speaks.
    messages: BTreeMap<String, u64>,
    /// The other lines.
    lines: u64,
    chars: u64,
    left_out: LeftOut,
    unwritten: Unwritten,
}

impl File {
    pub(super) fn new(
        choices: Choices,
        about: About,
        clock: Clock,
        (refusals, tool_lines): (Vec<Refusal>, usize),
    ) -> Self {
        Self {
            choices,
            about,
            clock,
            refusals,
            tool_lines,
            out: String::new(),
            calls: Calls::new(),
            mind: Mind::default(),
            place: Place::default(),
            asked: None,
            messages: BTreeMap::new(),
            lines: 0,
            chars: 0,
            left_out: LeftOut::default(),
            unwritten: Unwritten::default(),
        }
    }

    /// What was written since this was last asked.
    pub(super) fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    /// How many rows it holds.
    pub(super) fn rows(&self) -> u64 {
        self.messages
            .values()
            .sum::<u64>()
            .saturating_add(self.lines)
    }

    /// How many characters of their texts.
    pub(super) fn chars(&self) -> u64 {
        self.chars
    }

    /// A moment on this Mac's clock, with its offset where that is not the one
    /// of today.
    fn when(&self, at: DateTime<Utc>) -> String {
        let zone = self.clock.zone;
        let said = zone.wall(at).format("%Y-%m-%d %H:%M:%S").to_string();
        let offset = zone.offset(at);
        if offset == zone.offset(self.clock.now) {
            said
        } else {
            format!("{said} (UTC{offset})")
        }
    }

    /// The top of the file. A file of the lines as captured has none: each of
    /// its lines is a row, but for the last.
    pub(super) fn head(&mut self) {
        let facts = self.facts();
        match self.choices.form {
            Form::Captured => {}
            Form::Markdown => {
                let title = format!("# Session {}\n\n", self.about.session);
                self.out.push_str(&title);
                for (name, said) in facts {
                    self.out.push_str(&format!("- **{name}:** {said}\n"));
                }
                self.out.push_str("\n---\n\n");
            }
            Form::Text => {
                self.out.push_str("SuperX session export\n");
                let names = facts.iter().map(|(name, _)| name.len());
                let width = names.max().unwrap_or(0);
                for (name, said) in facts {
                    self.out.push_str(&format!("{name:width$}  {said}\n"));
                }
                self.out.push('\n');
            }
        }
    }

    fn facts(&self) -> Vec<(&'static str, String)> {
        let holds = match self.choices.include {
            Include::Conversation => "the conversation: every message, and every attachment, system line and pull request, each where it happened, the oldest first",
            Include::Everything => "everything: every captured line of the session, each where it happened, the oldest first",
        };
        let tools = match self.choices.tools {
            Tools::Full => "tool calls and output in full".to_string(),
            Tools::First => format!(
                "tool calls and output: the first {} lines of each",
                self.tool_lines
            ),
            Tools::Out => "tool calls and output left out, their size kept".to_string(),
        };
        let now = self.clock.now;
        let mut facts = vec![("session", self.about.session.to_string())];
        if let Some((from, to)) = self.about.span {
            facts.push(("from", self.when(from)));
            facts.push(("to", self.when(to)));
        }
        let begins = self.about.begins.clone();
        facts.extend(begins.map(|begins| ("begins", begins)));
        facts.push(("exported", self.when(now)));
        facts.push(("holds", format!("{holds} · {tools}")));
        facts.push(("rows", "every one held for the session when the export began, counted on the last line, with those left out and why".to_string()));
        if let Some(far) = self.about.first_read {
            let far = crate::say::percent(far);
            facts.push(("not yet read", format!("the program was still reading what was captured, {far} of it, when the export began: later lines are missing")));
        }
        let offset = self.clock.zone.offset(now);
        facts.push(("times", format!("on this Mac's clock (UTC{offset}), at the moment the agent wrote the line; a line that says no time has none")));
        let words = self.choices.only_said.clone();
        facts.extend(words.map(|words| ("only rows with", format!("“{words}”"))));
        facts.push(("each request", "closes with its id, model, effort and token counts; each thinking block says how long it took, and each tool result how its call was allowed, where the line records it".to_string()));
        facts.push(("not written", "the links between the lines (ids, version, entry point, and the marks of a helper's and a program's line), the agent's own second copy of a tool's result, thinking signatures, the bytes of images: each image is named with its type and size; and every other field a message records beside its content: the end of the file names each, with how many messages have it. The form “as captured” holds them all".to_string()));
        facts
    }

    /// One row; its text, or none when the database gave no row.
    pub(super) fn row(&mut self, place: &places::Place, given: Option<&LineText>) {
        let Some(text) = given.and_then(|given| given.text.as_deref()) else {
            if place.chars == 0 {
                self.left_out.without_text += 1;
            } else {
                self.left_out.not_given += 1;
            }
            return;
        };
        if let Some(words) = &self.choices.only {
            let shown = parts(&self.about.session.agent, place, given, &self.refusals);
            if !words.are_in(&shown) {
                self.left_out.without_words += 1;
                return;
            }
        }
        self.chars = self
            .chars
            .saturating_add(crate::len64(text.chars().count()));
        let role = given.and_then(|given| given.role.clone());
        let kind = given.and_then(|given| given.kind.as_deref());
        match kind {
            None => {
                let role = role.unwrap_or_else(|| "message".to_string());
                *self.messages.entry(role.clone()).or_insert(0) += 1;
                self.write(place, text, |file, json| file.message(&role, json));
            }
            Some(kind) => {
                self.lines += 1;
                self.write(place, text, |file, json| file.other(kind, json));
            }
        }
    }

    /// Writes one line: as it was captured, or its heading and its pieces.
    fn write(
        &mut self,
        place: &places::Place,
        text: &str,
        apart: impl Fn(&mut Self, &Json) -> (String, Vec<Piece>),
    ) {
        if self.choices.form == Form::Captured {
            self.out.push_str(text);
            self.out.push('\n');
            return;
        }
        let Ok(json) = serde_json::from_str::<Json>(text) else {
            let whole = vec![Piece::Verbatim(text.to_string())];
            let time = place.at.map(|at| format!(" · {}", self.when(at)));
            let heading = "not read as a line".to_string() + time.as_deref().unwrap_or("");
            return self.put(&heading, false, &whole, &Beside::default());
        };
        let (heading, pieces) = apart(self, &json);
        let mut heading = heading;
        if let Some(at) = place.at {
            heading.push_str(&format!(" · {}", self.when(at)));
        }
        let mind = Mind::of(&json);
        if mind.model.is_some() && mind != self.mind {
            let names = [mind.model.as_deref(), mind.effort.as_deref()];
            for name in names.into_iter().flatten() {
                heading.push_str(&format!(" · {}", self.code(name)));
            }
            self.mind = mind;
        }
        self.placed(&heading, &pieces, &json);
    }

    /// The same with the folder it works in, where that changed.
    fn placed(&mut self, heading: &str, pieces: &[Piece], json: &Json) {
        let place = Place::of(json);
        let has_moved = place.folder.is_some() && place != self.place;
        if has_moved {
            self.place = place;
        }
        self.put(heading, has_moved, pieces, &Beside::of(json));
        // The newest line of a request has its counters as they ended.
        if let Some(asked) = Asked::of(json).filter(|asked| asked.usage.is_some()) {
            self.asked = Some(asked);
        }
    }

    fn put(&mut self, heading: &str, has_moved: bool, pieces: &[Piece], beside: &Beside) {
        let is_markdown = self.choices.form == Form::Markdown;
        let note = has_moved.then(|| self.works_in());
        let writing = Writing {
            form: self.choices.form,
            tools: self.choices.tools,
            tool_lines: self.tool_lines,
            beside,
        };
        let pieces = match pieces {
            [] if is_markdown => "*(no content captured)*\n\n".to_string(),
            [] => "    (no content captured)\n".to_string(),
            some => some.iter().map(|piece| writing.piece(piece)).collect(),
        };
        let written = if is_markdown {
            let note = note.map(|note| format!("*{note}*\n\n"));
            format!("### {heading}\n\n{}{pieces}", note.as_deref().unwrap_or(""))
        } else {
            let note = note.map(|note| format!("    {note}\n"));
            format!("[{heading}]\n{}{pieces}\n", note.as_deref().unwrap_or(""))
        };
        self.out.push_str(&written);
    }

    /// The heading and the pieces of a message. The next request, or the
    /// operator's next turn, ends the request before it; the result of one of
    /// its own calls does not, which can come between two of its blocks.
    fn message(&mut self, role: &str, json: &Json) -> (String, Vec<Piece>) {
        let next = Asked::of(json);
        let open = self.asked.as_ref();
        let is_next = next.is_some_and(|next| open.is_some_and(|open| open.id != next.id));
        if is_next || role == "user" {
            self.close();
        }
        if *self.about.session.agent == *"antigravity" {
            return (role.to_string(), Pieces::antigravity(json).0);
        }
        let mut pieces = Pieces::default();
        match json.pointer("/message/content") {
            Some(content) => {
                self.unwritten.add(json);
                pieces.content(content, &mut self.calls);
            }
            None => pieces.0.push(Piece::Other {
                label: "captured line".to_string(),
                json: json.clone(),
            }),
        }
        let is_helper = json.get("isSidechain").and_then(Json::as_bool) == Some(true);
        let helper = json.get("agentId").and_then(Json::as_str);
        let heading = match (is_helper, helper) {
            (false, _) => role.to_string(),
            (true, None) => format!("{role} · subagent"),
            (true, Some(id)) => format!("{role} · subagent {id}"),
        };
        (heading, pieces.0)
    }

    fn other(&mut self, kind: &str, json: &Json) -> (String, Vec<Piece>) {
        if REQUESTS.contains(&kind) {
            self.close();
        }
        if *self.about.session.agent == *"antigravity" {
            return (kind.to_string(), Pieces::antigravity(json).0);
        }
        line(kind, json, &mut self.calls)
    }

    /// The request that ended: its id, model, effort and counters, once.
    fn close(&mut self) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        let said = asked.said(|name| self.code(name));
        let written = match self.choices.form {
            Form::Markdown => format!("*{said}*\n\n"),
            Form::Text => format!("    [{said}]\n\n"),
            Form::Captured => return,
        };
        self.out.push_str(&written);
    }

    fn code(&self, name: &str) -> String {
        match self.choices.form {
            Form::Markdown => code(name),
            Form::Text | Form::Captured => name.to_string(),
        }
    }

    fn works_in(&self) -> String {
        let folder = self.place.folder.as_deref().unwrap_or("");
        let branch = self.place.branch.as_deref();
        let branch = branch.map(|branch| format!(" · branch {}", self.code(branch)));
        let branch = branch.as_deref().unwrap_or("");
        format!("working in {}{branch}", self.code(folder))
    }

    /// The fields of its messages that it does not hold, above the last line,
    /// which the page reads and which stays short.
    fn name_unwritten(&mut self) {
        let Some(said) = self.unwritten.said(|name| self.code(name)) else {
            return;
        };
        let written = match self.choices.form {
            Form::Markdown => format!("---\n\n**{UNWRITTEN}** · {said}\n\n"),
            Form::Text => format!("{UNWRITTEN} · {said}\n\n"),
            Form::Captured => return,
        };
        self.out.push_str(&written);
    }

    /// The last line: what the file holds, and what it does not and why.
    pub(super) fn foot(&mut self) {
        self.close();
        self.name_unwritten();
        let messages: u64 = self.messages.values().sum();
        let roles = self.messages.iter();
        let roles: Vec<_> = roles
            .map(|(role, n)| format!("{} {role}", count(*n)))
            .collect();
        let mut said = vec![many(self.rows(), "row", "rows")];
        let by = if roles.is_empty() {
            String::new()
        } else {
            format!(" ({})", roles.join(", "))
        };
        said.push(many(messages, "message", "messages") + &by);
        said.push(many(self.lines, "transcript line", "transcript lines"));
        said.push(many(self.chars, "character", "characters"));
        let left = self.left_out;
        let why = [
            (left.without_text, "that hold no text"),
            (left.not_given, "the database did not give"),
            (left.without_words, "without the words"),
            (self.about.other_kinds, "of kinds that were not asked for"),
        ];
        let why = why.into_iter().filter(|(n, _)| *n > 0);
        let why: Vec<_> = why.map(|(n, why)| format!("{} {why}", count(n))).collect();
        if !why.is_empty() {
            said.push(format!("rows left out: {}", why.join(", ")));
        }
        let end = last_line(self.choices.form, END, &said.join(" · "));
        self.out.push_str(&end);
    }
}

/// The last line of a file that ended before its rows did.
pub(super) fn broken(form: Form, said: &str) -> String {
    last_line(form, NOT_WHOLE, said)
}

fn last_line(form: Form, begins: &str, said: &str) -> String {
    match form {
        Form::Markdown => format!("---\n\n**{begins}** · {said}\n"),
        Form::Text => format!("{begins} · {said}\n"),
        Form::Captured => {
            let mut last = serde_json::Map::new();
            last.insert(begins.to_string(), Json::String(said.to_string()));
            format!("{}\n", Json::Object(last))
        }
    }
}

#[cfg(test)]
#[path = "../tests/export/file.rs"]
mod tests;
