//! What a conversation shows of a line of Claude Code.

use std::borrow::Cow;

use serde_json::Value as Json;

use crate::claude::line::{Attachment, Block, Content, Message, Raw};
use crate::claude::{
    is_of_operator, is_queued_turn, EMPTIED, NOT_WRITTEN, OTHER_DESCRIBES, PICTURE, STOPPED,
};
use crate::params::Refusal;
use crate::refused::refuser;
use crate::shown::{Form, Forms, Words, PUT_IN};
use crate::who::Who;

/// What stands beside a line the program says something of itself in.
const SYSTEM: &str = "system line";

/// The parts of a line: one at least.
pub(crate) fn forms<'r>(raw: &'r Raw, refusals: &'r [Refusal]) -> Forms<'r> {
    let message = raw.message.as_ref();
    let mut forms = match raw.r#type.as_str() {
        "assistant" => message.map_or_else(Vec::new, wrote),
        "user" => message.map_or_else(Vec::new, |message| user(raw, message, refusals)),
        "attachment" => raw.attachment.iter().map(attached).collect(),
        "system" => vec![system(raw)],
        "pr-link" => raw.pr_number.map(pull).into_iter().collect(),
        _ => Vec::new(),
    };
    if forms.is_empty() {
        forms.push(Form::put_in(PUT_IN, Some(&raw.r#type), Words::whole_line()));
    }
    Forms {
        reply: message
            .filter(|_| raw.r#type == "assistant")
            .and_then(|message| message.id.clone()),
        is_helper: raw.is_sidechain,
        forms,
    }
}

fn blocks(message: &Message) -> &[Block] {
    match &message.content {
        Some(Content::Blocks(blocks)) => blocks,
        Some(Content::Text(_)) | None => &[],
    }
}

/// The parts of a line of a reply.
fn wrote(message: &Message) -> Vec<Form<'_>> {
    if let Some(Content::Text(text)) = &message.content {
        return vec![Form::new(Who::Wrote, Words::said(text))];
    }
    let place = blocks(message).iter().enumerate();
    place.map(|(nth, block)| written(nth, block)).collect()
}

fn written(nth: usize, block: &Block) -> Form<'_> {
    match block.r#type.as_str() {
        "text" => Form::new(Who::Wrote, Words::said(text(&block.text))),
        "thinking" => Form::new(Who::Thought, Words::said(text(&block.thinking))),
        "tool_use" => Form {
            name: block.name.as_deref().map(Cow::Borrowed),
            said: block.input.as_ref().and_then(described).map(Cow::Borrowed),
            input: block.input.as_ref(),
            ..Form::new(Who::Called, Words::none())
        },
        // A block of another type, as it is written.
        _ => Form::new(Who::Wrote, whole(nth)),
    }
}

fn text(held: &Option<String>) -> &str {
    held.as_deref().unwrap_or("")
}

/// The block of this place, as it is written.
fn whole<'r>(nth: usize) -> Words<'r> {
    Words::Written(format!("/message/content/{nth}"))
}

/// What a call is described by.
fn described(input: &Json) -> Option<&str> {
    let mut names = crate::claude::DESCRIBES.iter().chain(&OTHER_DESCRIBES);
    let field = |name: &&str| input.get(name)?.as_str().filter(|text| !text.is_empty());
    names.find_map(field)
}

/// The parts of a line of type user: each result; or all it says.
fn user<'r>(raw: &'r Raw, message: &'r Message, refusals: &'r [Refusal]) -> Vec<Form<'r>> {
    let blocks = blocks(message);
    let is_result = |block: &Block| block.r#type == "tool_result";
    if !blocks.iter().any(is_result) {
        let said = said(message.content.as_ref());
        return vec![Form::new(whose(raw, &said), Words::Said(said)).labelled()];
    }
    let place = blocks.iter().enumerate();
    place
        .map(|(nth, block)| match (is_result(block), &block.text) {
            (true, _) => answered(raw, block, refusals),
            // What stands beside a result in one line.
            (false, Some(text)) => Form::put_in(PUT_IN, None, Words::said(text)),
            (false, None) => Form::put_in(PUT_IN, Some(&block.r#type), whole(nth)),
        })
        .collect()
}

/// What a line of type user that holds no result is.
fn whose(raw: &Raw, said: &str) -> Who {
    if raw.is_compact_summary {
        Who::Carried
    } else if said.starts_with(STOPPED) {
        Who::Stopped
    } else if is_of_operator(raw) && !NOT_WRITTEN.iter().any(|begins| said.starts_with(begins)) {
        Who::You
    } else {
        Who::Program
    }
}

/// What a call gave.
fn answered<'r>(raw: &'r Raw, block: &'r Block, refusals: &'r [Refusal]) -> Form<'r> {
    let text = block.content.as_ref().map_or(Cow::Borrowed(""), texts);
    let is_error = block.is_error.unwrap_or(false);
    let first = is_error.then(|| text.lines().next().unwrap_or(""));
    let by = refuser(raw.tool_denial_kind.as_deref(), first, refusals);
    let who = match (by, is_error) {
        (Some(_), _) => Who::Refused,
        (None, true) => Who::Failed,
        (None, false) => Who::Answered,
    };
    Form {
        by: by.map(Cow::Borrowed),
        ..Form::new(who, Words::Said(text))
    }
}

/// All the text of a content, a picture in it by its name.
fn said(content: Option<&Content>) -> Cow<'_, str> {
    match content {
        None => Cow::Borrowed(""),
        Some(Content::Text(text)) => Cow::Borrowed(text),
        Some(Content::Blocks(blocks)) => {
            let text = |block: &Block| {
                let own = block.text.as_ref();
                own.map_or_else(|| named(&block.r#type), ToString::to_string)
            };
            joined(blocks.iter().map(text))
        }
    }
}

/// All the text of a value that is a text or a list of blocks; a block that
/// holds none, by its name when it is a picture, else as it is written.
fn texts(value: &Json) -> Cow<'_, str> {
    if let Some(text) = value.as_str() {
        return Cow::Borrowed(text);
    }
    let Some(blocks) = value.as_array() else {
        return Cow::Owned(value.to_string());
    };
    let field = |block: &Json, name: &str| Some(block.get(name)?.as_str()?.to_string());
    joined(blocks.iter().map(|block| match field(block, "text") {
        Some(text) => text,
        None if field(block, "type").as_deref() == Some("image") => PICTURE.to_string(),
        None => block.to_string(),
    }))
}

fn joined<'t>(texts: impl Iterator<Item = String>) -> Cow<'t, str> {
    Cow::Owned(texts.collect::<Vec<_>>().join("\n"))
}

/// What stands for a block without a text: `(picture)`, `(document)`.
fn named(kind: &str) -> String {
    match kind {
        "image" => PICTURE.to_string(),
        other => format!("({other})"),
    }
}

/// What was sent beside the conversation: a turn the operator wrote while the
/// agent worked, or something of the program.
fn attached(sent: &Attachment) -> Form<'_> {
    if is_queued_turn(sent) {
        let text = sent.prompt.as_ref().map_or(Cow::Borrowed(""), texts);
        return Form::new(Who::Queued, Words::Said(text));
    }
    let whole = Words::Written("/attachment".to_string());
    Form::put_in(PUT_IN, sent.r#type.as_deref(), whole)
}

/// A line the program says something of itself in.
fn system(raw: &Raw) -> Form<'_> {
    if raw.subtype.as_deref() == Some(EMPTIED) {
        return Form::new(Who::Emptied, Words::none());
    }
    let content = raw.content.as_ref().and_then(Json::as_str);
    let words = content.filter(|text| !text.is_empty());
    let words = words.map_or_else(Words::whole_line, Words::said);
    Form::put_in(SYSTEM, raw.subtype.as_deref(), words)
}

fn pull<'r>(number: u64) -> Form<'r> {
    Form {
        name: Some(number.to_string().into()),
        ..Form::new(Who::Pull, Words::none())
    }
}

impl Form<'_> {
    /// With what stands beside it, when the program put it in.
    fn labelled(mut self) -> Self {
        if self.who == Who::Program {
            self.name = Some(PUT_IN.into());
        }
        self
    }
}

#[cfg(test)]
#[path = "tests/shown_claude.rs"]
mod tests;
