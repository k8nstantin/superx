use super::*;
use serde_json::json;

fn other(label: &str, json: Json) -> Piece {
    let label = label.to_string();
    Piece::Other { label, json }
}

#[test]
fn a_line_of_antigravity_has_its_words_its_calls_and_its_other_fields() {
    let reply = json!({ "type": "PLANNER_RESPONSE", "step_index": 3, "thinking": "Hm.",
        "content": "I look.", "tool_calls": [{ "name": "run", "args": { "c": "ls" }, "z": 1 }] });
    let expected = [
        Piece::Thinking("Hm.".into()),
        Piece::Text("I look.".into()),
        Piece::Call {
            name: "run".into(),
            id: None,
            more: Some(json!({ "z": 1 })),
            input: json!({ "c": "ls" }),
        },
        other("fields", json!({ "step_index": 3 })),
        Piece::Record(json!({ "type": "PLANNER_RESPONSE" })),
    ];
    assert_eq!(line(&reply), expected);
    let given = json!({ "type": "GENERIC", "status": "ERROR", "content": "no" });
    let pieces = line(&given);
    let [Piece::Result {
        is_error: Some(true),
        parts,
        ..
    }, rest, _] = pieces.as_slice()
    else {
        panic!("{pieces:?}")
    };
    assert_eq!(parts.as_slice(), [Given::Text("no".into())]);
    assert_eq!(rest, &other("fields", json!({ "status": "ERROR" })));
}
