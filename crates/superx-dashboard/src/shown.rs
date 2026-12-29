//! What a conversation shows of a line: its parts, each with who wrote it or
//! what happened. [`crate::shown_claude`] and [`crate::shown_antigravity`]
//! take a line of their agent apart; here the parts become what is sent.

use std::borrow::Cow;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use ts_rs::TS;

use crate::facts::Text;
use crate::instead::{is_note, Kept, FILE};
use crate::params::Refusal;
use crate::who::{Who, Whos};
use crate::{shown_antigravity, shown_claude};

/// What stands beside a line that is not of the form it should have.
const NOT_READ: &str = "not read as a line";
/// What stands beside a row that holds neither a text nor anything else.
const NO_TEXT: &str = "a row that holds nothing";
/// What stands beside a file, before its path.
const KEPT: &str = "a file the agent keeps beside the conversation";
/// What stands beside what the capture noted.
const NOTED: &str = "a note of the capture";
/// What stands beside a line the agent's program put in.
pub(crate) const PUT_IN: &str = "put in by the agent's program";
/// The field of a call that stands beside its tool, and so not again below.
const DESCRIPTION: &str = "description";

/// The words of a part.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Words<'r> {
    /// These.
    Said(Cow<'r, str>),
    /// What the line holds at this JSON pointer, as it is written there; the
    /// whole line at the empty one.
    Written(String),
}

impl<'r> Words<'r> {
    pub(crate) fn none() -> Self {
        Self::Said(Cow::Borrowed(""))
    }

    pub(crate) fn said(text: impl Into<Cow<'r, str>>) -> Self {
        Self::Said(text.into())
    }

    pub(crate) fn whole_line() -> Self {
        Self::Written(String::new())
    }

    fn of(self, line: &'r str) -> Cow<'r, str> {
        match self {
            Self::Said(text) => text,
            Self::Written(at) if at.is_empty() => Cow::Borrowed(line),
            Self::Written(at) => {
                let value = match serde_json::from_str::<Json>(line) {
                    Ok(whole) => whole.pointer(&at).map(ToString::to_string),
                    Err(_) => None,
                };
                // What cannot be found alone is shown with all around it.
                value.map_or(Cow::Borrowed(line), Cow::Owned)
            }
        }
    }
}

/// One part of a line, borrowed from it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Form<'r> {
    /// What it is.
    pub(crate) who: Who,
    /// The tool, the kind of a line the program put in, or a pull request.
    pub(crate) name: Option<Cow<'r, str>>,
    /// How the model describes a call; what kind a line of the program is.
    pub(crate) said: Option<Cow<'r, str>>,
    /// Who refused.
    pub(crate) by: Option<Cow<'r, str>>,
    /// Its words.
    pub(crate) words: Words<'r>,
    /// The input of a call.
    pub(crate) input: Option<&'r Json>,
}

impl<'r> Form<'r> {
    pub(crate) fn new(who: Who, words: Words<'r>) -> Self {
        Self {
            who,
            name: None,
            said: None,
            by: None,
            words,
            input: None,
        }
    }

    /// A line of the program, by what stands beside it.
    pub(crate) fn put_in(label: &'static str, kind: Option<&'r str>, words: Words<'r>) -> Self {
        Self {
            name: Some(label.into()),
            said: kind.map(Cow::Borrowed),
            ..Self::new(Who::Program, words)
        }
    }
}

/// A line taken apart.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Forms<'r> {
    /// The id of the reply it is of.
    pub(crate) reply: Option<Text>,
    /// Whether a helper agent wrote it.
    pub(crate) is_helper: bool,
    /// Its parts, in their order: one at least.
    pub(crate) forms: Vec<Form<'r>>,
}

impl Forms<'_> {
    /// What the line is.
    pub(crate) fn whos(&self) -> Whos {
        let helper = self.is_helper.then_some(Who::Helper);
        self.forms
            .iter()
            .map(|form| form.who)
            .chain(helper)
            .collect()
    }
}

/// What every line that gives no facts is read for: when it was written, and
/// its number. Each agent has its own names for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct Stamp {
    /// When.
    #[serde(alias = "created_at", default)]
    pub(crate) timestamp: Option<DateTime<Utc>>,
    /// Its number in the session.
    #[serde(default)]
    pub(crate) step_index: Option<i64>,
}

impl Stamp {
    /// Of a line; empty for one that says neither.
    pub(crate) fn of(line: &str) -> Self {
        serde_json::from_str(line).unwrap_or(Self {
            timestamp: None,
            step_index: None,
        })
    }
}

/// A text as it is sent: whole, or its beginning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Folded {
    /// The text, or as much of it as is shown at first.
    pub text: String,
    /// How many characters it has in all.
    #[ts(type = "number")]
    pub chars: u64,
    /// Whether there is more of it than here.
    pub is_folded: bool,
}

impl Folded {
    /// `text`, to `most` characters when it has more; all of it without
    /// `most`.
    #[must_use]
    pub fn of(text: &str, most: Option<usize>) -> Self {
        let end = most.and_then(|most| text.char_indices().nth(most));
        let kept = end.and_then(|(end, _)| text.get(..end));
        Self {
            text: kept.unwrap_or(text).to_string(),
            chars: crate::len64(text.chars().count()),
            is_folded: kept.is_some(),
        }
    }
}

/// One field of the input of a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "TalkField", export_to = "../ui/src/generated/")]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its value: a text as it is, anything else as it is written.
    pub value: Folded,
}

/// One part of a line, as it is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "TalkPart", export_to = "../ui/src/generated/")]
pub struct Part {
    /// What it is.
    pub who: Who,
    /// The tool, what stands beside a line of the program, or the number of a
    /// pull request.
    pub name: Option<String>,
    /// How the model describes a call; what kind a line of the program is.
    pub said: Option<String>,
    /// Who refused.
    pub by: Option<String>,
    /// Its words; of a call, how many characters its input has.
    pub words: Folded,
    /// The input of a call, field by field.
    pub fields: Vec<Field>,
}

impl Part {
    /// `form` of `line`, a text of more than `most` characters folded.
    pub(crate) fn of(form: Form<'_>, line: &str, most: Option<usize>) -> Self {
        let owned = |text: Option<Cow<'_, str>>| text.map(Cow::into_owned);
        let words = form.words.of(line);
        let words = match form.input {
            None => Folded::of(&words, most),
            Some(input) => Folded {
                text: String::new(),
                chars: crate::len64(input.to_string().chars().count()),
                is_folded: false,
            },
        };
        let is_described = form.said.is_some();
        Self {
            who: form.who,
            name: owned(form.name),
            said: owned(form.said),
            by: owned(form.by),
            words,
            fields: form
                .input
                .map_or_else(Vec::new, |input| fields(input, is_described, most)),
        }
    }
}

/// The fields of a call's input; an input that is no object is one field.
fn fields(input: &Json, is_described: bool, most: Option<usize>) -> Vec<Field> {
    let field = |name: &str, value: &Json| Field {
        name: name.to_string(),
        value: match value.as_str() {
            Some(text) => Folded::of(text, most),
            None => Folded::of(&value.to_string(), most),
        },
    };
    let Some(all) = input.as_object() else {
        return vec![field("input", input)];
    };
    let below = all
        .iter()
        .filter(|(name, _)| !is_described || name.as_str() != DESCRIPTION);
    below.map(|(name, value)| field(name, value)).collect()
}

/// Whose line it is, and of which kind when an event holds it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source<'r> {
    /// The agent of its session.
    pub(crate) agent: &'r str,
    /// The kind the event says; none for a message.
    pub(crate) kind: Option<&'r str>,
    /// Whether it is of the conversation.
    pub(crate) is_talk: bool,
}

/// A line's reply, whether a helper wrote it, and its parts, as they are sent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Taken {
    /// The id of the reply it is of.
    pub(crate) reply: Option<Text>,
    /// Whether a helper agent wrote it.
    pub(crate) is_helper: bool,
    /// Its parts.
    pub(crate) parts: Vec<Part>,
}

/// What is shown of `line`; none of its text is left out but for what is past
/// `most` characters, which is said.
pub(crate) fn taken(
    line: Option<&str>,
    from: Source<'_>,
    refusals: &[Refusal],
    most: Option<usize>,
) -> Taken {
    let Some(line) = line else {
        return alone(Form::put_in(NO_TEXT, from.kind, Words::none()), "", most);
    };
    if !from.is_talk {
        return beside(from.kind, line, most);
    }
    let apart = |forms: Forms<'_>| Taken {
        reply: forms.reply,
        is_helper: forms.is_helper,
        parts: forms
            .forms
            .into_iter()
            .map(|form| Part::of(form, line, most))
            .collect(),
    };
    let read = match from.agent {
        "claude_code" => serde_json::from_str(line)
            .ok()
            .map(|raw| apart(shown_claude::forms(&raw, refusals))),
        "antigravity" => serde_json::from_str(line)
            .ok()
            .map(|raw| apart(shown_antigravity::forms(&raw))),
        _ => None,
    };
    read.unwrap_or_else(|| {
        let form = Form::put_in(NOT_READ, from.kind, Words::whole_line());
        alone(form, line, most)
    })
}

/// A row that is not of the conversation: a file with what it held, else the
/// whole line.
fn beside(kind: Option<&str>, line: &str, most: Option<usize>) -> Taken {
    let json = match kind {
        Some(FILE) => serde_json::from_str::<Json>(line).ok(),
        _ => None,
    };
    if let Some(file) = json.as_ref().and_then(Kept::of) {
        let form = Form::put_in(KEPT, Some(file.path), Words::said(file.content));
        return alone(form, line, most);
    }
    let label = if kind.is_some_and(is_note) {
        NOTED
    } else {
        PUT_IN
    };
    alone(Form::put_in(label, kind, Words::whole_line()), line, most)
}

/// A line that is one part.
fn alone(form: Form<'_>, line: &str, most: Option<usize>) -> Taken {
    Taken {
        reply: None,
        is_helper: false,
        parts: vec![Part::of(form, line, most)],
    }
}

#[cfg(test)]
#[path = "tests/shown.rs"]
mod tests;
