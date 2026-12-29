use super::*;
use crate::made::row;
use serde_json::{json, Value as Json};

fn text(text: &str) -> Value {
    Value::String(text.into())
}

fn object(fields: &[(&str, Value)]) -> Object {
    let mut object = Object::new();
    for (name, value) in fields {
        object.insert(*name, value.clone());
    }
    object
}

fn row_of(event: Option<&str>, kind: Option<&str>, instead: Option<Object>) -> LineText {
    LineText {
        id: row(),
        event: event.map(ToString::to_string),
        session: None,
        key: None,
        role: None,
        kind: kind.map(ToString::to_string),
        text: None,
        instead: instead.map(Value::Object),
    }
}

fn file(content: Value) -> LineText {
    let kept = object(&[("path", text("memory/a.md")), ("content", content)]);
    let payload = object(&[("kind", text("file")), ("line", Value::Object(kept))]);
    row_of(Some("transcript_event"), Some("file"), Some(payload))
}

fn json_of(line: LineText) -> Json {
    let line = with_text(line);
    assert!(line.instead.is_none());
    serde_json::from_str(&line.text.expect("a text")).expect("JSON")
}

#[test]
fn a_file_is_its_text_or_its_bytes_whole() {
    let said = "a\r\n\u{0} \"é😀";
    let line = json_of(file(text(said)));
    let kept = Kept::of(&line).expect("a file");
    assert_eq!((kept.path, kept.content), ("memory/a.md", said));
    assert!(kept.is_text);

    let bytes: Vec<u8> = (0..=u8::MAX).collect();
    let line = json_of(file(Value::Bytes(bytes.clone().into())));
    let kept = Kept::of(&line).expect("a file");
    assert!(!kept.is_text);
    assert_eq!(BASE64_STANDARD.decode(kept.content), Ok(bytes));
    assert_eq!(
        beside_content(&line),
        json!({ "kind": "file", "line": { "path": "memory/a.md" } })
    );
    for other in [json!({}), json!({ "line": { "content": "x" } }), json!(1)] {
        assert!(Kept::of(&other).is_none(), "{other}");
    }
}

#[test]
fn a_note_of_the_capture_has_its_fields_and_the_name_of_its_event() {
    let payload = object(&[("error", text("cut")), ("file", text("/p/a"))]);
    let line = row_of(Some(CAPTURE_ERROR), None, Some(payload));
    assert_eq!(with_text(line.clone()).kind.as_deref(), Some(CAPTURE_ERROR));
    assert_eq!(json_of(line), json!({ "error": "cut", "file": "/p/a" }));
    assert!(is_note("transcript_replaced") && !is_note("file"));
}

#[test]
fn a_row_from_before_texts_were_kept_is_the_parsed_copy_of_its_line() {
    let copy = Value::Object(object(&[("type", text("system"))]));
    let event = object(&[("kind", text("system")), ("line", copy.clone())]);
    let event = row_of(Some("transcript_event"), Some("system"), Some(event));
    assert_eq!(json_of(event), json!({ "type": "system" }));
    let message = object(&[("content", text("c")), ("raw", copy)]);
    let said = with_text(row_of(None, None, Some(message)));
    assert_eq!(said.kind, None, "still a message");
    assert_eq!(said.text.as_deref(), Some(r#"{"type":"system"}"#));
    // Without a copy, what it has.
    let bare = object(&[("content", text("c")), ("raw", Value::None)]);
    let bare = json_of(row_of(None, None, Some(bare)));
    assert_eq!(bare, json!({ "content": "c", "raw": null }));
}

#[test]
fn a_text_stays_as_it_is_and_a_row_that_holds_nothing_has_none() {
    let mut line = file(text("x"));
    line.text = Some("the text".into());
    assert_eq!(with_text(line).text.as_deref(), Some("the text"));
    let empty = with_text(row_of(Some("transcript_event"), None, None));
    assert_eq!((empty.text, empty.kind), (None, None));
}
