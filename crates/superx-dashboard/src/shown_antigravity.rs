//! What a conversation shows of a line of Antigravity.

use std::borrow::Cow;

use serde_json::Value as Json;

use crate::antigravity::line::{Raw, ToolCall};
use crate::antigravity::{operators_words, DESCRIBES, FAILED};
use crate::shown::{Form, Forms, Words, PUT_IN};
use crate::who::Who;

/// The parts of a line: one at least. Its replies are named by their session
/// and step, which the caller adds.
pub(crate) fn forms(raw: &Raw) -> Forms<'_> {
    let content = raw.content.as_deref().filter(|text| !text.is_empty());
    let mut forms = match raw.r#type.as_str() {
        "USER_INPUT" => turn(content.unwrap_or("")),
        "PLANNER_RESPONSE" => reply(raw, content),
        "GENERIC" => {
            let who = match raw.status.as_deref() == Some(FAILED) {
                true => Who::Failed,
                false => Who::Answered,
            };
            vec![Form::new(who, Words::said(content.unwrap_or("")))]
        }
        "CHECKPOINT" => {
            let carried = content.map(|text| Form::new(Who::Carried, Words::said(text)));
            let emptied = Form::new(Who::Emptied, Words::none());
            std::iter::once(emptied).chain(carried).collect()
        }
        _ => Vec::new(),
    };
    if forms.is_empty() {
        forms.push(Form::put_in(PUT_IN, Some(&raw.r#type), Words::whole_line()));
    }
    Forms {
        reply: None,
        is_helper: false,
        forms,
    }
}

/// The operator's words; and the whole, when the program put more around them.
fn turn(content: &str) -> Vec<Form<'_>> {
    let words = operators_words(content);
    let whole = Form::put_in(PUT_IN, None, Words::said(content));
    let around = (words.len() < content.trim().len()).then_some(whole);
    std::iter::once(Form::new(Who::You, Words::said(words)))
        .chain(around)
        .collect()
}

/// What a reply thought, wrote and called.
fn reply<'r>(raw: &'r Raw, content: Option<&'r str>) -> Vec<Form<'r>> {
    let thought = raw.thinking.as_ref().and_then(thinking);
    let thought = thought.map(|text| Form::new(Who::Thought, Words::Said(text)));
    let wrote = content.map(|text| Form::new(Who::Wrote, Words::said(text)));
    let calls = raw.tool_calls.iter().map(called);
    thought.into_iter().chain(wrote).chain(calls).collect()
}

/// The thinking a line holds; none when it holds none.
fn thinking(value: &Json) -> Option<Cow<'_, str>> {
    match value {
        Json::Null => None,
        Json::String(text) => (!text.is_empty()).then_some(Cow::Borrowed(text)),
        Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
            Some(Cow::Owned(value.to_string()))
        }
    }
}

fn called(call: &ToolCall) -> Form<'_> {
    let field = |name: &&str| call.args.as_ref()?.get(name)?.as_str();
    let said = DESCRIBES.iter().chain(&["CommandLine"]).find_map(field);
    Form {
        name: Some(Cow::Borrowed(&call.name)),
        said: said.map(|text| Cow::Borrowed(text.trim_matches('"'))),
        input: call.args.as_ref(),
        ..Form::new(Who::Called, Words::none())
    }
}

#[cfg(test)]
#[path = "tests/shown_antigravity.rs"]
mod tests;
