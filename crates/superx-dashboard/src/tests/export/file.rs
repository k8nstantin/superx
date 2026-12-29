use super::*;
use crate::find::Words;
use crate::made::{at, fallbacks, row, zone};
use crate::who::Whos;
use serde_json::json;
use superx_jeffe::Lines;

fn choices(form: Form) -> Choices {
    Choices {
        include: Include::Conversation,
        tools: Tools::Full,
        form,
        only: None,
        only_said: None,
    }
}

fn file(choices: Choices) -> File {
    let about = About {
        session: SessionName::parse("claude_code/one").unwrap(),
        span: Some((at(1), at(60))),
        begins: None,
        first_read: None,
        other_kinds: 3,
    };
    let clock = Clock {
        now: at(100),
        zone: zone(),
    };
    File::new(choices, about, clock, (fallbacks().refusals, 20))
}

/// A row `secs` after noon; one with a kind is no message.
fn given(
    secs: i64,
    role: Option<&str>,
    kind: Option<&str>,
    text: &str,
) -> (places::Place, LineText) {
    let place = places::Place {
        id: row(),
        lines: Lines::Message,
        at: Some(at(secs)),
        step: None,
        chars: crate::len64(text.len()),
        whos: Whos::default(),
        is_talk: true,
    };
    let line = LineText {
        id: place.id,
        event: None,
        session: None,
        key: None,
        role: role.map(ToString::to_string),
        kind: kind.map(ToString::to_string),
        text: Some(text.to_string()),
        instead: None,
    };
    (place, line)
}

fn reply(id: &str, text: &str, out: u64) -> String {
    json!({ "type": "assistant", "cwd": "/w/kite", "gitBranch": "7-tail", "effort": "high",
        "requestId": id, "message": { "model": "m-1", "usage": { "output_tokens": out },
            "content": [{ "type": "text", "text": text }] } })
    .to_string()
}

fn user(text: &str) -> String {
    json!({ "type": "user", "message": { "content": text } }).to_string()
}

fn written(choices: Choices, rows: &[(places::Place, LineText)]) -> String {
    let mut file = file(choices);
    for (place, line) in rows {
        file.row(place, Some(line));
    }
    file.foot();
    file.take()
}

fn talk() -> Vec<(places::Place, LineText)> {
    vec![
        given(1, Some("user"), None, &user("Go.")),
        given(2, Some("assistant"), None, &reply("q1", "I look.", 4)),
        given(3, Some("assistant"), None, &reply("q1", "Done.", 9)),
        given(4, Some("user"), None, &user("Good.")),
        given(
            5,
            None,
            Some("system"),
            r#"{"type":"system","subtype":"s"}"#,
        ),
    ]
}

#[test]
fn a_conversation_as_plain_text_line_for_line() {
    let expected = "\
[user · 2026-12-26 12:00:01]
    Go.
    record: {\"type\":\"user\"}

[assistant · 2026-12-26 12:00:02 · m-1 · high]
    working in /w/kite · branch 7-tail
    I look.
    record: {\"cwd\":\"/w/kite\",\"effort\":\"high\",\"gitBranch\":\"7-tail\",\"message\":{\"model\":\"m-1\",\"usage\":{\"output_tokens\":4}},\"requestId\":\"q1\",\"type\":\"assistant\"}

[assistant · 2026-12-26 12:00:03]
    Done.
    record: {\"cwd\":\"/w/kite\",\"effort\":\"high\",\"gitBranch\":\"7-tail\",\"message\":{\"model\":\"m-1\",\"usage\":{\"output_tokens\":9}},\"requestId\":\"q1\",\"type\":\"assistant\"}

    [request q1 · m-1 · effort high · tokens: 9 out]

[user · 2026-12-26 12:00:04]
    Good.
    record: {\"type\":\"user\"}

[system · s · 2026-12-26 12:00:05]
    (no content captured)
    record: {\"type\":\"system\"}

end of export · 5 rows · 4 messages (2 assistant, 2 user) · 1 other row · CHARS characters · rows left out: 3 of kinds that were not asked for
";
    let rows = talk();
    let chars: usize = rows
        .iter()
        .map(|(_, line)| line.text.as_ref().unwrap().chars().count())
        .sum();
    let expected = expected.replace("CHARS", &chars.to_string());
    assert_eq!(written(choices(Form::Text), &rows), expected);
}

#[test]
fn a_conversation_as_markdown_line_for_line() {
    let whole = written(choices(Form::Markdown), &talk());
    let expected = "\
### user · 2026-12-26 12:00:01

Go.

**record**

```json
{\"type\":\"user\"}
```

### assistant · 2026-12-26 12:00:02 · `m-1` · `high`

*working in `/w/kite` · branch `7-tail`*

I look.

**record**

```json
{\"cwd\":\"/w/kite\",\"effort\":\"high\",\"gitBranch\":\"7-tail\",\"message\":{\"model\":\"m-1\",\"usage\":{\"output_tokens\":4}},\"requestId\":\"q1\",\"type\":\"assistant\"}
```

### assistant · 2026-12-26 12:00:03

Done.

**record**

```json
{\"cwd\":\"/w/kite\",\"effort\":\"high\",\"gitBranch\":\"7-tail\",\"message\":{\"model\":\"m-1\",\"usage\":{\"output_tokens\":9}},\"requestId\":\"q1\",\"type\":\"assistant\"}
```

*request `q1` · `m-1` · effort high · tokens: 9 out*

### user · 2026-12-26 12:00:04

Good.

**record**

```json
{\"type\":\"user\"}
```

### system · s · 2026-12-26 12:00:05

*(no content captured)*

**record**

```json
{\"type\":\"system\"}
```

---

**end of export** · 5 rows · ";
    assert!(whole.starts_with(expected), "{whole}");
}

#[test]
fn lines_as_captured_are_theirs_byte_for_byte_and_the_last_counts_them() {
    let odd = "{ \"type\":\"user\",  \"message\":{\"content\":\"\\u00e4 é\"}, \"n\": 1.0 }";
    let rows = [
        given(1, Some("user"), None, odd),
        given(2, None, None, "no json"),
    ];
    let whole = written(choices(Form::Captured), &rows);
    let last = whole.strip_prefix(&format!("{odd}\nno json\n")).unwrap();
    let last: Json = serde_json::from_str(last).unwrap();
    let said = last["end of export"].as_str().unwrap();
    assert!(
        said.starts_with("2 rows · 2 messages (1 message, 1 user)"),
        "{said}"
    );
    let mut file = file(choices(Form::Captured));
    file.head();
    assert_eq!(file.take(), "", "each line but the last is a row");
}

#[test]
fn the_head_says_the_session_its_time_and_the_choices() {
    let mut chosen = choices(Form::Text);
    chosen.tools = Tools::First;
    chosen.only_said = Some("Kite".to_string());
    let mut file = file(chosen);
    file.about.begins = Some("It begins before 26 November.".to_string());
    file.about.first_read = Some(0.42);
    file.head();
    let head = file.take();
    assert!(head.starts_with("SuperX session export\n"));
    for (name, said) in [
        ("session", "claude_code/one\n"),
        ("from", "2026-12-26 12:00:01\n"),
        ("to", "2026-12-26 12:01:00\n"),
        ("begins", "It begins before 26 November.\n"),
        ("exported", "2026-12-26 12:01:40\n"),
        ("only rows with", "“Kite”\n"),
    ] {
        let line = format!("\n{name:14}  {said}");
        assert!(head.contains(&line), "{line:?} is not in\n{head}");
    }
    assert!(head.contains("the first 20 lines of each\n") && head.contains("42% of it"));
}

#[test]
fn every_row_that_is_not_written_is_counted_with_its_reason() {
    let mut chosen = choices(Form::Text);
    chosen.only = Words::typed("KITE");
    let mut file = file(chosen);
    let (mut empty, _) = given(1, None, None, "");
    empty.chars = 0;
    file.row(&empty, None);
    let (lost, _) = given(2, None, None, "x");
    file.row(&lost, None);
    for text in ["a kite", "a string"] {
        let (place, line) = given(3, Some("user"), None, &user(text));
        file.row(&place, Some(&line));
    }
    assert_eq!(file.rows(), 1);
    file.foot();
    let whole = file.take();
    let why = "rows left out: 1 that hold nothing, 1 the database did not give, 1 without the words, 3 of kinds that were not asked for\n";
    assert!(whole.ends_with(why), "{whole}");
    assert!(whole.contains("a kite") && !whole.contains("a string"));
}

#[test]
fn a_file_beside_the_conversation_is_in_every_form_and_obeys_the_choice_for_tools() {
    let line = |content: Json| {
        json!({ "kind": "file", "session": "s", "file": "/p/v1", "line": { "type": "file",
            "path": "v2", "bytes": 90_001, "modified": "v3", "content": content } })
    };
    let texts = line(json!("one\n```\ntwo\n"));
    let bytes = line(json!({ "base64": "AAEC" }));
    let note = json!({ "source": "v4", "error": "v5" });
    let rows = |agent_kind: &[(&str, &Json)]| -> Vec<_> {
        let row = |(kind, json): &(&str, &Json)| given(1, None, Some(kind), &json.to_string());
        agent_kind.iter().map(row).collect()
    };
    let rows = rows(&[("file", &texts), ("file", &bytes), ("capture_error", &note)]);
    let plain = written(choices(Form::Text), &rows);
    assert!(
        plain.contains("[file · v2 · ")
            && plain.contains("        one\n        ```\n        two\n"),
        "{plain}"
    );
    let marked = written(choices(Form::Markdown), &rows);
    assert!(
        marked.contains("````text\none\n```\ntwo\n````\n"),
        "{marked}"
    );
    for whole in [plain, marked] {
        for value in [
            "/p/v1",
            "90001",
            "v3",
            "bytes in base64",
            "AAEC",
            "v4",
            "v5",
        ] {
            assert!(whole.contains(value), "{value} is not in\n{whole}");
        }
        assert!(!whole.contains("rows left out: 1"), "{whole}");
    }
    let captured = written(choices(Form::Captured), &rows);
    let lines: Vec<Json> = captured
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[..3], [texts, bytes, note]);
    let mut without = choices(Form::Text);
    without.tools = Tools::Out;
    let without = written(without, &rows);
    assert!(without.contains("(content left out, 3 lines)"), "{without}");
}

#[test]
fn a_line_that_is_no_json_is_written_as_it_is() {
    let whole = written(
        choices(Form::Text),
        &[given(1, Some("user"), None, "{ cut")],
    );
    assert!(
        whole.starts_with("[not read as a line · 2026-12-26 12:00:01]\n    { cut\n\n"),
        "{whole}"
    );
}

#[test]
fn a_file_that_is_not_whole_never_says_that_it_is() {
    for form in [Form::Text, Form::Markdown, Form::Captured] {
        let last = broken(form, "it stopped");
        assert!(last.contains("export not whole") && last.contains("it stopped"));
        assert!(!last.contains(END), "{last}");
    }
}

/// The types of blocks the file says in words of its own: `tool call`, and so
/// on.
const SAID: [&str; 6] = [
    "text",
    "thinking",
    "tool_use",
    "tool_result",
    "image",
    "fallback",
];

/// Every text and number in `json`, wherever it stands.
fn leaves(json: &Json) -> Vec<String> {
    let mut left = vec![json];
    let mut found = Vec::new();
    while let Some(held) = left.pop() {
        match held {
            Json::Array(items) => left.extend(items),
            Json::Object(fields) => left.extend(fields.values()),
            Json::String(text) => found.push(text.clone()),
            Json::Number(number) => found.push(number.to_string()),
            Json::Null | Json::Bool(_) => {}
        }
    }
    found
}

#[test]
fn every_value_and_every_unknown_field_of_every_kind_of_line_is_in_the_file() {
    let message = |role: &str| {
        json!({ "type": role, "uuid": "v01", "sessionId": "v02", "version": "v03",
            "requestId": "v04", "novel": { "deep": ["v05", 90_061] }, "error": "v07",
            "toolRefusal": { "why": "v08" }, "userFeedback": "v09", "isSidechain": false,
            "toolUseResult": { "stdout": "v10" }, "mcpMeta": { "a": "v11" },
            "thinkingDurationMs": 90_012,
            "message": { "id": "v13", "model": "v14", "stop_reason": "v15",
                "usage": { "output_tokens": 90_016, "novel": "v17" }, "content": [
                { "type": "thinking", "thinking": "v18", "signature": "v19" },
                { "type": "text", "text": "v20", "citations": ["v21"] },
                { "type": "tool_use", "id": "v22", "name": "v23", "input": { "c": "v24" }, "novel": "v25" },
                { "type": "tool_result", "tool_use_id": "v26", "is_error": false, "content": [
                    { "type": "text", "text": "v27" },
                    { "type": "image", "source": { "media_type": "v28", "data": "v29" } } ] },
                { "type": "image", "source": { "media_type": "v30", "data": "v31" } },
                { "type": "fallback", "from": { "model": "v32", "x": "v33" }, "to": { "model": "v34" } },
                { "type": "novel", "x": "v35" } ] } })
    };
    let others = [
        json!({ "type": "system", "uuid": "v40", "subtype": "v41", "durationMs": 90_042,
            "messageCount": 7, "content": "v43", "novel": "v44" }),
        json!({ "type": "attachment", "uuid": "v45", "renderedRole": "v46",
            "attachment": { "type": "v47", "x": "v48" }, "rendered": [{ "content": "v49", "y": "v50" }] }),
        json!({ "type": "api-request-shape", "shapeHash": "v51", "shape": { "novel": "v52",
            "system": [{ "type": "v53", "text": "v54" }],
            "tools": [{ "name": "v55", "description": "v56", "schema": "v57" }] } }),
        json!({ "type": "api-request-blob", "hash": "v58",
            "message": { "role": "v59", "content": "v60", "x": "v61" } }),
        json!({ "type": "api-request", "querySource": "v62", "params": { "model": "v63" } }),
        json!({ "type": "novel", "content": { "x": "v64" } }),
    ];
    let mut rows = Vec::new();
    for role in ["user", "assistant"] {
        let line = message(role);
        rows.push((given(1, Some(role), None, &line.to_string()), line));
    }
    for line in others {
        let kind = line["type"].as_str().unwrap().to_string();
        rows.push((given(2, None, Some(&kind), &line.to_string()), line));
    }
    for form in [Form::Text, Form::Markdown] {
        for (row, line) in &rows {
            let whole = written(choices(form), std::slice::from_ref(row));
            let values = leaves(line).into_iter();
            for value in values.filter(|value| !SAID.contains(&value.as_str())) {
                assert!(
                    whole.contains(&value),
                    "{value} of {line} is not in\n{whole}"
                );
            }
        }
    }
}
