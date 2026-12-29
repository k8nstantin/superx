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
        session: None,
        key: None,
        role: role.map(ToString::to_string),
        kind: kind.map(ToString::to_string),
        text: Some(text.to_string()),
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

[assistant · 2026-12-26 12:00:02 · m-1 · high]
    working in /w/kite · branch 7-tail
    I look.

[assistant · 2026-12-26 12:00:03]
    Done.

    [request q1 · m-1 · effort high · tokens: 9 out]

[user · 2026-12-26 12:00:04]
    Good.

[system · s · 2026-12-26 12:00:05]
    (no content captured)

end of export · 5 rows · 4 messages (2 assistant, 2 user) · 1 transcript line · CHARS characters · rows left out: 3 of kinds that were not asked for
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

### assistant · 2026-12-26 12:00:02 · `m-1` · `high`

*working in `/w/kite` · branch `7-tail`*

I look.

### assistant · 2026-12-26 12:00:03

Done.

*request `q1` · `m-1` · effort high · tokens: 9 out*

### user · 2026-12-26 12:00:04

Good.

### system · s · 2026-12-26 12:00:05

*(no content captured)*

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
    let why = "rows left out: 1 that hold no text, 1 the database did not give, 1 without the words, 3 of kinds that were not asked for\n";
    assert!(whole.ends_with(why), "{whole}");
    assert!(whole.contains("a kite") && !whole.contains("a string"));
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

#[test]
fn the_end_names_each_field_of_a_message_that_is_not_written() {
    let refused = r#"{"type":"user","toolRefusal":{"why":"x"},"message":{"content":"Go.","stop_reason":null}}"#;
    let rows = [given(1, Some("user"), None, refused)];
    let named = "fields of messages not written · 1 message.stop_reason, 1 toolRefusal\n\nend of export · 1 row · ";
    let text = written(choices(Form::Text), &rows);
    assert!(text.contains(named), "{text}");
    let markdown = written(choices(Form::Markdown), &rows);
    let named = "---\n\n**fields of messages not written** · 1 `message.stop_reason`, 1 `toolRefusal`\n\n---\n\n**end of export** · 1 row · ";
    assert!(markdown.contains(named), "{markdown}");
    let captured = written(choices(Form::Captured), &rows);
    assert!(
        captured.starts_with(&format!("{refused}\n{{\"end of export\"")),
        "{captured}"
    );
    let bare = r#"{"type":"user","error":"e"}"#;
    let whole = written(choices(Form::Text), &[given(1, Some("user"), None, bare)]);
    assert!(
        whole.contains("\"error\": \"e\"") && !whole.contains("not written"),
        "{whole}"
    );
}
