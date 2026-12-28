//! A line of Claude Code into facts: the one file that knows its fields.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value as Json;
use superx_jeffe::value::Uuid;

use crate::did::{edits, Did, Printed, Shell};
use crate::facts::{Act, Asked, Done, Fact, Line, Piece, Text, Tokens, Wrote};
use crate::{counts, NotRead};

/// How the text begins of a line that says the operator stopped the agent.
const STOPPED: &str = "[Request interrupted by user";
/// How texts begin that stand where the operator's own would.
const NOT_WRITTEN: [&str; 2] = ["[Request interrupted", "This session is being continued"];
/// Where a turn typed by the operator came from, when it has no origin.
const TYPED: [&str; 3] = ["typed", "queued", "suggestion_accepted"];
/// Why a reply ended when the agent handed over to the operator.
const ENDS_TURN: [&str; 3] = ["end_turn", "stop_sequence", "refusal"];
/// The model of a line the program wrote itself.
const SYNTHETIC: &str = "<synthetic>";
/// The branch git names when none is checked out.
const NO_BRANCH: &str = "HEAD";
/// What stands for a turn that is a picture alone.
const PICTURE: &str = "(picture)";
/// The fields a call is described by, the first there is.
const DESCRIBES: [&str; 6] = [
    "description",
    "file_path",
    "pattern",
    "query",
    "url",
    "skill",
];
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    r#type: String,
    uuid: Option<Uuid>,
    timestamp: Option<DateTime<Utc>>,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_compact_summary: bool,
    agent_id: Option<Text>,
    cwd: Option<Text>,
    git_branch: Option<Text>,
    effort: Option<Text>,
    subtype: Option<String>,
    prompt_source: Option<String>,
    origin: Option<Origin>,
    message: Option<Message>,
    attachment: Option<Attachment>,
    tool_use_result: Option<Json>,
    pr_repository: Option<Text>,
    pr_number: Option<u64>,
}

#[derive(Deserialize)]
struct Origin {
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Text>,
    model: Option<Text>,
    stop_reason: Option<String>,
    usage: Option<Usage>,
    content: Option<Content>,
}

#[derive(Default, Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<Creation>,
    output_tokens: Option<u64>,
    output_tokens_details: Option<Details>,
}

#[derive(Deserialize)]
struct Creation {
    ephemeral_5m_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Details {
    thinking_tokens: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    r#type: String,
    text: Option<String>,
    id: Option<Text>,
    name: Option<Text>,
    input: Option<Json>,
    tool_use_id: Option<Text>,
    content: Option<Json>,
    is_error: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    r#type: Option<String>,
    command_mode: Option<String>,
    origin: Option<Origin>,
    #[serde(default)]
    is_meta: bool,
    prompt: Option<Json>,
}

/// What a line of Claude Code says; `row` is the row that holds it.
///
/// # Errors
///
/// It is not JSON, or lacks what every line of its type has.
pub fn read(text: &str, row: Uuid) -> Result<Line, NotRead> {
    let raw: Raw = serde_json::from_str(text).map_err(|_not_its_form| NotRead::Form)?;
    let facts = match raw.r#type.as_str() {
        "assistant" => reply(&raw)?,
        "user" => user(&raw, row)?,
        "attachment" => queued(&raw)?,
        "system" => system(&raw)?,
        "pr-link" => pull(&raw)?,
        _ => Vec::new(),
    };
    Ok(Line {
        mark: raw.uuid.map(|uuid| uuid.as_u128()),
        at: raw.timestamp,
        facts,
    })
}

fn time(raw: &Raw) -> Result<DateTime<Utc>, NotRead> {
    raw.timestamp.ok_or(NotRead::Time)
}

/// The helper agent a line is of.
fn helper(raw: &Raw) -> Option<Text> {
    let unnamed = || Text::from("helper");
    raw.is_sidechain
        .then(|| raw.agent_id.clone().unwrap_or_else(unnamed))
}

fn reply(raw: &Raw) -> Result<Vec<Fact>, NotRead> {
    let message = raw.message.as_ref().ok_or(NotRead::Form)?;
    let (Some(id), Some(model)) = (&message.id, &message.model) else {
        return Ok(Vec::new());
    };
    if &**model == SYNTHETIC {
        return Ok(Vec::new());
    }
    let at = time(raw)?;
    let ends = |why: &String| ENDS_TURN.contains(&why.as_str());
    let piece = Piece {
        id: id.clone(),
        at,
        helper: helper(raw),
        model: Some(model.clone()),
        effort: raw.effort.clone(),
        folders: raw.cwd.iter().cloned().collect(),
        branch: raw
            .git_branch
            .clone()
            .filter(|name| &**name != NO_BRANCH && !name.is_empty()),
        tokens: message.usage.as_ref().map_or(Tokens::default(), tokens),
        wrote: wrote(message),
        ends_turn: message.stop_reason.as_ref().is_some_and(ends),
    };
    let mut facts = vec![Fact::Reply(piece)];
    for block in blocks(message) {
        if let ("tool_use", Some(call)) = (block.r#type.as_str(), &block.id) {
            facts.push(Fact::Asked(call.clone(), asked(id, raw, at, block)));
        }
    }
    Ok(facts)
}

/// What one line of a reply wrote. Whether the reply thought is its usage's to
/// say, so it is not said here.
fn wrote(message: &Message) -> Wrote {
    let count = |text: &str| crate::len64(text.chars().count());
    let blocks = blocks(message);
    let texts = blocks.iter().filter(|block| block.r#type == "text");
    let chars: u64 = texts
        .filter_map(|block| block.text.as_deref())
        .map(count)
        .sum();
    let alone = match &message.content {
        Some(Content::Text(text)) => count(text),
        Some(Content::Blocks(_)) | None => 0,
    };
    Wrote {
        chars: chars + alone,
        called: blocks.iter().any(|block| block.r#type == "tool_use"),
        thought: None,
    }
}

fn tokens(usage: &Usage) -> Tokens {
    let stored = usage.cache_creation_input_tokens.unwrap_or(0);
    let five = usage
        .cache_creation
        .as_ref()
        .and_then(|creation| creation.ephemeral_5m_input_tokens)
        .unwrap_or(0)
        .min(stored);
    let details = usage.output_tokens_details.as_ref();
    Tokens {
        new: usage.input_tokens.unwrap_or(0),
        cached: usage.cache_read_input_tokens.unwrap_or(0),
        stored_hour: stored - five,
        stored_five: five,
        written: usage.output_tokens.unwrap_or(0),
        thinking: details.and_then(|details| details.thinking_tokens),
    }
}

fn blocks(message: &Message) -> &[Block] {
    match &message.content {
        Some(Content::Blocks(blocks)) => blocks,
        Some(Content::Text(_)) | None => &[],
    }
}

fn asked(reply: &Text, raw: &Raw, at: DateTime<Utc>, block: &Block) -> Asked {
    let field = |name: &str| -> Option<Text> {
        let value = block.input.as_ref()?.get(name)?.as_str()?;
        Some(value.into())
    };
    let tool: Text = block.name.clone().unwrap_or_else(|| "".into());
    let command = field("command");
    let shell = command.as_deref();
    let shell = shell.map(|command| Box::new(Shell::of(command, raw.cwd.as_deref())));
    Asked {
        reply: reply.clone(),
        at,
        place: None,
        act: match &*tool {
            "Bash" => Act::Run,
            "Edit" | "Write" | "NotebookEdit" => Act::Edit,
            "Read" => Act::Read,
            _ => Act::Other,
        },
        tool,
        said: DESCRIBES.iter().find_map(|name| field(name)),
        command,
        file: field("file_path").or_else(|| field("notebook_path")),
        did: Did {
            edit: block.input.as_ref().and_then(edits::asked),
            shell,
        },
    }
}

/// A line of type user: results, a stop, a turn, or what the program sent in
/// the operator's place. Each is what the next reply answers.
fn user(raw: &Raw, row: Uuid) -> Result<Vec<Fact>, NotRead> {
    let message = raw.message.as_ref().ok_or(NotRead::Form)?;
    let at = time(raw)?;
    let mut facts = vec![Fact::Prompted(helper(raw), at)];
    let is_result = |block: &&Block| block.r#type == "tool_result";
    let results: Vec<&Block> = blocks(message).iter().filter(is_result).collect();
    for block in &results {
        if let Some(call) = &block.tool_use_id {
            let mut done = done(block, at, row);
            // What the agent recorded is of its line: of one result alone.
            let own = raw.tool_use_result.as_ref().filter(|_| results.len() == 1);
            done.edit = own.and_then(edits::recorded);
            facts.push(Fact::Done(call.clone(), done));
        }
    }
    let said = said(message.content.as_ref());
    if said.starts_with(STOPPED) {
        facts.push(Fact::Stopped(at));
    }
    let of_operator = match raw
        .origin
        .as_ref()
        .and_then(|origin| origin.kind.as_deref())
    {
        Some(kind) => kind == "human",
        None => raw
            .prompt_source
            .as_ref()
            .is_some_and(|from| TYPED.contains(&from.as_str())),
    };
    let is_other = !results.is_empty() || raw.is_sidechain || raw.is_meta || raw.is_compact_summary;
    if of_operator && !is_other {
        facts.extend(turn(at, &said));
    }
    Ok(facts)
}

/// The text of a content: its own, or that of its text blocks.
fn said(content: Option<&Content>) -> String {
    match content {
        None => String::new(),
        Some(Content::Text(text)) => text.clone(),
        Some(Content::Blocks(blocks)) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| block.text.as_deref())
                .collect();
            texts.join(" ")
        }
    }
}

/// The turn that `text` is, unless it only stands where one would.
fn turn(at: DateTime<Utc>, text: &str) -> Option<Fact> {
    let is_other = NOT_WRITTEN.iter().any(|begins| text.starts_with(begins));
    let text = if text.is_empty() { PICTURE } else { text };
    (!is_other).then(|| Fact::Turn(at, text.into()))
}

/// A turn the operator wrote while the agent worked.
fn queued(raw: &Raw) -> Result<Vec<Fact>, NotRead> {
    let Some(sent) = &raw.attachment else {
        return Err(NotRead::Form);
    };
    let is_prompt = sent.r#type.as_deref() == Some("queued_command")
        && sent.command_mode.as_deref() == Some("prompt");
    let from = sent
        .origin
        .as_ref()
        .and_then(|origin| origin.kind.as_deref());
    if !is_prompt || sent.is_meta || from.is_some_and(|kind| kind != "human") {
        return Ok(Vec::new());
    }
    let at = time(raw)?;
    let text = sent.prompt.as_ref().map_or(String::new(), texts);
    let mut facts: Vec<Fact> = turn(at, &text).into_iter().collect();
    facts.push(Fact::Prompted(None, at));
    Ok(facts)
}

fn system(raw: &Raw) -> Result<Vec<Fact>, NotRead> {
    if raw.subtype.as_deref() != Some("compact_boundary") {
        return Ok(Vec::new());
    }
    Ok(vec![Fact::Emptied(time(raw)?)])
}

fn pull(raw: &Raw) -> Result<Vec<Fact>, NotRead> {
    match (&raw.pr_repository, raw.pr_number) {
        (Some(repository), Some(number)) => Ok(vec![Fact::Pull(repository.clone(), number)]),
        _ => Err(NotRead::Form),
    }
}

/// The texts of a value that is a text or a list of blocks.
fn texts(value: &Json) -> String {
    if let Some(text) = value.as_str() {
        return text.to_string();
    }
    let blocks = value.as_array().map_or(&[][..], Vec::as_slice);
    let texts: Vec<&str> = blocks
        .iter()
        .filter_map(|block| block.get("text")?.as_str())
        .collect();
    texts.join(" ")
}

fn done(block: &Block, at: DateTime<Utc>, row: Uuid) -> Done {
    let text = block.content.as_ref().map_or(String::new(), texts);
    let first_line = || text.lines().next().unwrap_or("");
    Done {
        at,
        chars: crate::len64(text.chars().count()),
        error: block.is_error.unwrap_or(false).then(|| first_line().into()),
        cargo: counts::cargo(&text),
        pytest: counts::pytest(&text),
        edit: None,
        printed: Printed::of(&text),
        row,
    }
}

#[cfg(test)]
#[path = "tests/claude.rs"]
mod tests;
