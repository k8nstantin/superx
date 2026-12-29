use super::*;
use crate::made::fallbacks;
use crate::shown::{taken, Part, Source, Taken};
use serde_json::json;

fn shown(line: &Json) -> Taken {
    let source = Source {
        agent: "claude_code",
        kind: None,
        is_talk: true,
    };
    let line = line.to_string();
    let taken = taken(Some(&line), source, &fallbacks().refusals, None);
    // What the row is noted as when it is read is what the page shows of it.
    let raw: Raw = serde_json::from_str(&line).unwrap();
    let whos = forms(&raw, &fallbacks().refusals).whos();
    assert!(taken
        .parts
        .iter()
        .all(|part| whos.each().any(|who| who == part.who)));
    taken
}

/// The one part of a line.
fn part(line: &Json) -> Part {
    let mut parts = shown(line).parts;
    assert_eq!(parts.len(), 1, "{line}");
    parts.remove(0)
}

fn user(content: Json, more: Json) -> Json {
    let mut line = json!({ "type": "user" });
    line["message"]["content"] = content;
    let Json::Object(more) = more else {
        panic!("the fields are an object")
    };
    line.as_object_mut().unwrap().extend(more);
    line
}

#[test]
fn a_reply_shows_what_it_wrote_thought_and_called_in_its_order() {
    let taken = shown(
        &json!({ "type": "assistant", "isSidechain": true, "message": {
        "id": "r1", "content": [
            { "type": "thinking", "thinking": "Let me see." },
            { "type": "text", "text": "I look." },
            { "type": "tool_use", "id": "c1", "name": "Bash",
              "input": { "command": "ls -l", "description": "List files", "timeout": 5 } },
            { "type": "odd", "data": "as is" },
        ] } }),
    );
    assert_eq!(taken.reply.as_deref(), Some("r1"));
    assert!(taken.is_helper);
    let whos: Vec<_> = taken.parts.iter().map(|part| part.who).collect();
    assert_eq!(whos, [Who::Thought, Who::Wrote, Who::Called, Who::Wrote]);
    assert_eq!(taken.parts[0].words.text, "Let me see.");
    let call = &taken.parts[2];
    assert_eq!(call.name.as_deref(), Some("Bash"));
    assert_eq!(call.said.as_deref(), Some("List files"));
    let fields: Vec<_> = call
        .fields
        .iter()
        .map(|f| (&*f.name, &*f.value.text))
        .collect();
    // What stands beside the tool is not shown again below.
    assert_eq!(fields, [("command", "ls -l"), ("timeout", "5")]);
    let input = json!({ "command": "ls -l", "description": "List files", "timeout": 5 });
    assert_eq!(call.words.chars, crate::len64(input.to_string().len()));
    assert!(taken.parts[3].words.text.contains("\"as is\""));
}

#[test]
fn a_result_is_an_answer_a_failure_or_refused_and_by_whom() {
    let result = |content: Json, is_error: bool, more: Json| {
        let block = json!({ "type": "tool_result", "tool_use_id": "c1",
            "content": content, "is_error": is_error });
        part(&user(json!([block]), more))
    };
    let pictured = json!([{ "type": "text", "text": "ok" }, { "type": "image", "source": {} }]);
    let ok = result(pictured, false, json!({}));
    assert_eq!((ok.who, &*ok.words.text), (Who::Answered, "ok\n(picture)"));
    let failed = result(json!("Exit code 1\nno"), true, json!({}));
    assert_eq!((failed.who, failed.by), (Who::Failed, None));
    let kind = json!({ "toolDenialKind": "user-rejected" });
    let refused = result(json!("no"), true, kind);
    assert_eq!(
        (refused.who, refused.by.as_deref()),
        (Who::Refused, Some("you"))
    );
    let text = "Permission for this action was denied by rule";
    let by_text = result(json!(text), true, json!({}));
    assert_eq!(by_text.by.as_deref(), Some("auto mode"));
}

#[test]
fn a_line_of_type_user_is_the_operators_only_when_it_is() {
    let human = || json!({ "origin": { "kind": "human" } });
    let who = |content: &str, more: Json| part(&user(json!(content), more)).who;
    assert_eq!(who("Go on.", human()), Who::You);
    assert_eq!(who("Go on.", json!({ "promptSource": "typed" })), Who::You);
    assert_eq!(who("[Request interrupted by user]", human()), Who::Stopped);
    assert_eq!(
        who("Summary", json!({ "isCompactSummary": true })),
        Who::Carried
    );
    let meta = json!({ "origin": { "kind": "human" }, "isMeta": true });
    assert_eq!(who("Caveat", meta), Who::Program);
    let program = part(&user(json!("<reminder>"), json!({})));
    assert_eq!(program.name.as_deref(), Some(PUT_IN));
    let pictured = json!([{ "type": "text", "text": "See" }, { "type": "image" }]);
    assert_eq!(part(&user(pictured, human())).words.text, "See\n(picture)");
}

#[test]
fn what_stands_beside_a_result_in_one_line_is_shown_too() {
    let blocks = json!([
        { "type": "tool_result", "tool_use_id": "c1", "content": "ok" },
        { "type": "text", "text": "a note" },
    ]);
    let parts = shown(&user(blocks, json!({}))).parts;
    assert_eq!(parts.len(), 2);
    assert_eq!(
        (parts[1].who, &*parts[1].words.text),
        (Who::Program, "a note")
    );
}

#[test]
fn what_is_sent_beside_the_conversation_is_a_queued_turn_or_the_programs() {
    let queued = part(&json!({ "type": "attachment", "attachment":
        { "type": "queued_command", "commandMode": "prompt", "prompt": "And this." } }));
    assert_eq!(
        (queued.who, &*queued.words.text),
        (Who::Queued, "And this.")
    );
    let other = part(&json!({ "type": "attachment", "attachment":
        { "type": "todo", "items": 3 } }));
    assert_eq!(
        (other.who, other.said.as_deref()),
        (Who::Program, Some("todo"))
    );
    assert!(other.words.text.contains("\"items\":3"));
}

#[test]
fn system_lines_and_pull_requests_have_their_signs() {
    let boundary = json!({ "type": "system", "subtype": "compact_boundary", "content": "x" });
    assert_eq!(part(&boundary).who, Who::Emptied);
    let said = part(&json!({ "type": "system", "subtype": "info", "content": "Saved." }));
    assert_eq!(
        (said.name.as_deref(), &*said.words.text),
        (Some(SYSTEM), "Saved.")
    );
    // One that says nothing in words is shown as it is written.
    let bare = part(&json!({ "type": "system", "subtype": "turn_duration", "durationMs": 7 }));
    assert!(bare.words.text.contains("\"durationMs\":7"));
    let pull = part(&json!({ "type": "pr-link", "prNumber": 12 }));
    assert_eq!((pull.who, pull.name.as_deref()), (Who::Pull, Some("12")));
}
