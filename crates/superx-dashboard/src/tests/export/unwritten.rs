use super::*;
use serde_json::json;

#[test]
fn each_field_that_is_not_written_is_counted_by_its_name() {
    let mut left = Unwritten::default();
    assert_eq!(left.said(str::to_string), None);
    let line = json!({ "type": "user", "uuid": "u1", "toolRefusal": { "why": "x" }, "error": null,
        "serverClassifierContext": { "request": "r1", "context": "c" },
        "message": { "role": "user", "content": "Go.", "stop_reason": "end_turn" } });
    left.add(&line);
    left.add(&json!({ "toolRefusal": 1, "message": { "content": "Go." } }));
    let said = left.said(|name| format!("<{name}>")).unwrap();
    let each = [
        "1 <error>",
        "1 <message.stop_reason>",
        "1 <serverClassifierContext.context>",
        "2 <toolRefusal>",
    ];
    assert_eq!(said, each.join(", "));
}

#[test]
fn a_message_of_known_fields_alone_leaves_nothing_out() {
    let mut left = Unwritten::default();
    left.add(
        &json!({ "type": "assistant", "cwd": "/w", "effort": "high", "requestId": "q1",
        "message": { "id": "m", "model": "m-1", "usage": {}, "content": [] } }),
    );
    assert_eq!(left.said(str::to_string), None);
}
