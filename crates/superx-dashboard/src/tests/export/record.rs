use super::*;
use serde_json::json;

#[test]
fn every_field_of_a_message_but_its_content_is_kept_by_its_name() {
    let line = json!({ "uuid": "u", "novel": null, "toolUseResult": { "stdout": "a" },
        "message": { "role": "user", "content": "Go.", "stop_reason": null } });
    let kept = Piece::Tool {
        label: "toolUseResult".into(),
        json: json!({ "stdout": "a" }),
    };
    let record = json!({ "uuid": "u", "novel": null,
        "message": { "role": "user", "stop_reason": null } });
    assert_eq!(beside(&line), [kept, Piece::Record(record)]);
    assert!(beside(&json!({ "message": { "content": "Go." } })).is_empty());
}
