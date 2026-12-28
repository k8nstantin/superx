//! A line of Antigravity into facts: the one file that knows its fields.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value as Json;
use superx_jeffe::value::Uuid;

use crate::did::edits::{self, lines_of};
use crate::did::{Did, Edit, Printed, Shell, Texts};
use crate::facts::{Act, Asked, Done, Fact, Given, Line, Piece, SessionName, Text, Tokens, Wrote};
use crate::marks::Mark;
use crate::signs::{Heard, Signs};
use crate::{counts, NotRead};

/// The efforts a model's name can end in.
const EFFORTS: [&str; 3] = ["low", "medium", "high"];
/// What stands around the operator's own words.
const REQUEST: (&str, &str) = ("<USER_REQUEST>", "</USER_REQUEST>");
/// The status of a line that a later one takes the place of.
const NOT_FINAL: &str = "RUNNING";
/// The status of a result that failed.
const FAILED: &str = "ERROR";
/// The fields a call is described by, the first there is.
const DESCRIBES: [&str; 4] = ["toolSummary", "Path", "query", "Prompt"];
/// The characters that end a path inside a command.
const ENDS_PATH: &[char] = &[
    '"', '\'', '`', ';', '|', '&', '(', ')', '<', '>', ',', ':', '=',
];

#[derive(Deserialize)]
struct Raw {
    r#type: String,
    step_index: i64,
    status: Option<String>,
    created_at: DateTime<Utc>,
    content: Option<String>,
    thinking: Option<Json>,
    model: Option<String>,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    output_tokens: Option<u64>,
    #[serde(default)]
    tool_calls: Vec<ToolCall>,
}

#[derive(Deserialize)]
struct ToolCall {
    name: Text,
    args: Option<Json>,
}

/// What a line of `session` says; `row` is the row that holds it, and `signs`
/// what is looked for in answers.
///
/// # Errors
///
/// It is not JSON, or lacks what every line has.
pub fn read(session: &SessionName, text: &str, row: Uuid, signs: &Signs) -> Result<Line, NotRead> {
    let raw: Raw = serde_json::from_str(text).map_err(|_not_its_form| NotRead::Form)?;
    let is_running = raw.status.as_deref() == Some(NOT_FINAL);
    let facts = match raw.r#type.as_str() {
        "GENERIC" if is_running => {
            vec![Fact::Loose(raw.step_index, Given::Running(raw.created_at))]
        }
        _ if is_running => Vec::new(),
        "PLANNER_RESPONSE" => reply(session, &raw),
        "CHECKPOINT" => {
            let mut facts = reply(session, &raw);
            facts.push(Fact::Mark(raw.created_at, Mark::Emptied(None)));
            facts
        }
        "USER_INPUT" => turn(&raw),
        "GENERIC" => result(&raw, row, signs),
        _ => Vec::new(),
    };
    Ok(Line {
        mark: Some(mark(session, &raw)),
        at: Some(raw.created_at),
        facts,
    })
}

/// A line's identity: its step, its time and its status in its session.
fn mark(session: &SessionName, raw: &Raw) -> u128 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let half = |which: u8| {
        let mut hasher = DefaultHasher::new();
        (
            which,
            session,
            raw.step_index,
            raw.created_at,
            &raw.status,
            &raw.r#type,
        )
            .hash(&mut hasher);
        u128::from(hasher.finish())
    };
    half(0) << u64::BITS | half(1)
}

fn reply(session: &SessionName, raw: &Raw) -> Vec<Fact> {
    let tokens = [raw.input_tokens, raw.cache_read_tokens, raw.output_tokens];
    if raw.model.is_none() && tokens.iter().all(Option::is_none) {
        return Vec::new();
    }
    let id: Text = format!("{session}:{}", raw.step_index).into();
    let (model, effort) = raw.model.as_deref().map_or((None, None), named);
    let mut folders: Vec<Text> = Vec::new();
    for call in &raw.tool_calls {
        paths(call.args.as_ref(), &mut folders);
    }
    let is_checkpoint = raw.r#type == "CHECKPOINT";
    // What a checkpoint holds is the summary its context is emptied to: no
    // text of a reply, so it counts for no size of a token.
    let text = raw.content.as_deref().filter(|_| !is_checkpoint);
    let piece = Piece {
        id: id.clone(),
        at: raw.created_at,
        helper: None,
        model,
        effort,
        folders,
        branch: None,
        tokens: Tokens {
            new: raw.input_tokens.unwrap_or(0),
            cached: raw.cache_read_tokens.unwrap_or(0),
            written: raw.output_tokens.unwrap_or(0),
            ..Tokens::default()
        },
        wrote: Wrote {
            chars: text.map_or(0, |text| crate::len64(text.chars().count())),
            called: !raw.tool_calls.is_empty(),
            thought: Some(raw.thinking.as_ref().is_some_and(holds_text)),
        },
        ends_turn: raw.tool_calls.is_empty() && !is_checkpoint,
    };
    let mut facts = vec![Fact::Reply(piece)];
    for (nth, call) in raw.tool_calls.iter().enumerate() {
        let asked = asked(&id, raw, nth, call);
        facts.push(Fact::Asked(format!("{id}:{nth}").into(), asked));
    }
    facts
}

/// Whether a line's thinking holds anything: these lines keep its text and do
/// not count its tokens.
fn holds_text(thinking: &Json) -> bool {
    match thinking {
        Json::Null => false,
        Json::String(text) => !text.is_empty(),
        Json::Array(parts) => !parts.is_empty(),
        Json::Bool(_) | Json::Number(_) | Json::Object(_) => true,
    }
}

/// The model and the effort a name such as `gemini-4-argon-medium` says.
fn named(name: &str) -> (Option<Text>, Option<Text>) {
    match name.rsplit_once('-') {
        Some((model, effort)) if EFFORTS.contains(&effort) => {
            (Some(model.into()), Some(effort.into()))
        }
        Some(_) | None => (Some(name.into()), None),
    }
}

fn asked(reply: &Text, raw: &Raw, nth: usize, call: &ToolCall) -> Asked {
    let field = |name: &str| -> Option<Text> {
        let value = call.args.as_ref()?.get(name)?.as_str()?;
        Some(value.trim_matches('"').into())
    };
    let command = field("CommandLine");
    let shell = command.as_deref();
    // Its lines name no folder: a path that is not whole stays unknown.
    let shell = shell.map(|command| Box::new(Shell::of(command, None)));
    Asked {
        reply: reply.clone(),
        at: raw.created_at,
        place: Some((raw.step_index, nth)),
        tool: call.name.clone(),
        act: match &*call.name {
            "run_command" => Act::Run,
            "write_file" | "edit_file" => Act::Edit,
            "read_file" => Act::Read,
            _ => Act::Other,
        },
        said: DESCRIBES.iter().find_map(|name| field(name)),
        command,
        file: field("Path"),
        did: Did {
            edit: edit(call.args.as_ref()),
            texts: call.args.as_ref().map_or_else(Texts::default, |args| {
                edits::texts(args, "Replacement", "Target")
            }),
            shell,
        },
    }
}

/// What a call puts into a file and takes out of it.
fn edit(args: Option<&Json>) -> Option<Edit> {
    let lines = |name: &str| args?.get(name)?.as_str().map(lines_of);
    Some(Edit {
        added: lines("Content").or_else(|| lines("Replacement"))?,
        replaced: Some(lines("Target").unwrap_or(0)),
    })
}

/// Every path the arguments of a call name, each time it does.
fn paths(args: Option<&Json>, into: &mut Vec<Text>) {
    let fields = args.and_then(Json::as_object);
    for text in fields
        .into_iter()
        .flat_map(|fields| fields.values())
        .filter_map(Json::as_str)
    {
        let words = text
            .split(char::is_whitespace)
            .flat_map(|word| word.split(ENDS_PATH));
        into.extend(words.filter(|word| is_path(word)).map(Text::from));
    }
}

/// Whether a word is a path from the root, of two folders or more.
fn is_path(word: &str) -> bool {
    word.starts_with('/') && !word.starts_with("//") && word.matches('/').count() > 1
}

fn turn(raw: &Raw) -> Vec<Fact> {
    let mut facts = vec![Fact::Prompted(None, raw.created_at)];
    let content = raw.content.as_deref().unwrap_or("");
    let after = content.split_once(REQUEST.0).map(|(_, after)| after);
    let inside = after.map(|after| {
        after
            .split_once(REQUEST.1)
            .map_or(after, |(inside, _)| inside)
    });
    let text = inside.unwrap_or(content).trim();
    if !text.starts_with('/') {
        facts.push(Fact::Turn(raw.created_at, text.into()));
    }
    facts
}

fn result(raw: &Raw, row: Uuid, signs: &Signs) -> Vec<Fact> {
    let text = raw.content.as_deref().unwrap_or("");
    let is_error = raw.status.as_deref() == Some(FAILED);
    let done = Done {
        at: raw.created_at,
        chars: crate::len64(text.chars().count()),
        error: is_error.then(|| "".into()),
        cargo: counts::cargo(text),
        pytest: counts::pytest(text),
        edit: None,
        printed: Printed::of(text),
        heard: Heard::of(text, signs),
        row,
    };
    vec![
        Fact::Prompted(None, raw.created_at),
        Fact::Loose(raw.step_index, Given::Final(done)),
    ]
}

#[cfg(test)]
#[path = "tests/antigravity.rs"]
mod tests;
