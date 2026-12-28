use super::*;
use serde_json::json;

fn content(content: &Json) -> Vec<Piece> {
    let mut pieces = Pieces::default();
    pieces.content(content, &mut Calls::new());
    pieces.0
}

fn other(label: &str, json: Json) -> Piece {
    let label = label.to_string();
    Piece::Other { label, json }
}

fn note(said: &str) -> Piece {
    Piece::Note(said.to_string())
}

#[test]
fn a_message_is_its_blocks_in_their_order_and_a_result_names_its_call() {
    let pieces = content(&json!([
        { "type": "thinking", "thinking": "Hm.", "signature": "opaque" },
        { "type": "text", "text": "I look.", "citations": [1] },
        { "type": "tool_use", "id": "c1", "name": "Bash", "input": { "command": "ls" }, "caller": "x" },
        { "type": "tool_result", "tool_use_id": "c1", "is_error": true, "content": "no" },
    ]));
    let named = Some("Bash".to_string());
    let expected = [
        Piece::Thinking("Hm.".into()),
        Piece::Text("I look.".into()),
        other("text details", json!({ "citations": [1] })),
        Piece::Call {
            name: "Bash".into(),
            id: Some("c1".into()),
            more: Some(json!({ "caller": "x" })),
            input: json!({ "command": "ls" }),
        },
        Piece::Result {
            name: named,
            id: Some("c1".into()),
            is_error: true,
            more: None,
            parts: vec![Given::Text("no".into())],
        },
    ];
    assert_eq!(pieces, expected);
    assert_eq!(content(&json!("Go.")), [Piece::Text("Go.".into())]);
    assert!(content(&json!("")).is_empty());
}

#[test]
fn what_has_no_name_or_lacks_its_text_is_kept_whole() {
    for odd in [
        json!({ "type": "text" }),
        json!({ "type": "thinking", "thinking": 5 }),
        json!({ "type": "novel", "x": { "y": null } }),
        json!({ "type": "fallback", "from": 1 }),
    ] {
        let kind = odd["type"].as_str().unwrap().to_string();
        assert_eq!(content(&json!([odd])), [other(&kind, odd)]);
    }
    assert_eq!(content(&json!(7)), [other("content", json!(7))]);
    let loose = json!([[1], { "type": "text" }, { "type": "text", "text": "a", "b": 1 }]);
    let whole = loose.as_array().unwrap().clone();
    let whole: Vec<_> = whole.into_iter().map(Given::Json).collect();
    assert_eq!(given(&loose), whole);
}

#[test]
fn a_picture_is_named_by_its_type_and_size() {
    let data =
        json!({ "type": "image", "source": { "media_type": "image/png", "data": "AAAAAA==" } });
    let named = note("image · image/png · 4 bytes");
    assert_eq!(content(&json!([data])), [named]);
    let linked = json!({ "type": "image", "source": { "url": "x:y" } });
    assert_eq!(given(&json!([linked])), [Given::Note("image · x:y".into())]);
    let changed = json!([{ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } }]);
    assert_eq!(content(&changed), [note("model fallback · a → b")]);
}

#[test]
fn a_line_that_is_no_message_is_headed_by_its_kind_and_loses_no_field() {
    let mut calls = Calls::new();
    let (heading, pieces) = line(
        "system",
        &json!({ "type": "system", "uuid": "u", "subtype": "turn_duration", "durationMs": 1500,
            "messageCount": 2, "content": "# Done", "odd": 1 }),
        &mut calls,
    );
    assert_eq!(heading, "system · turn_duration");
    let expected = [
        note("the turn took 1.5 s"),
        note("2 messages"),
        Piece::Verbatim("# Done".into()),
        other("fields", json!({ "odd": 1 })),
    ];
    assert_eq!(pieces, expected);
    let (heading, pieces) = line(
        "attachment",
        &json!({ "type": "attachment", "attachment": { "type": "model", "id": 4 },
            "renderedRole": "system", "rendered": [{ "content": "<x>" }] }),
        &mut calls,
    );
    assert_eq!(heading, "attachment · model · sent as system");
    let recorded = other("as recorded", json!({ "id": 4 }));
    assert_eq!(pieces, [Piece::Verbatim("<x>".into()), recorded]);
}

#[test]
fn what_a_request_was_sent_with_is_said_whole() {
    let mut calls = Calls::new();
    let (heading, pieces) = line(
        "api-request-shape",
        &json!({ "shapeHash": "h", "shape": { "system": [{ "type": "text", "text": "Be good." }],
            "tools": [{ "name": "Bash", "description": "Runs", "schema": {} }], "more": 1 } }),
        &mut calls,
    );
    assert_eq!(heading, "system prompt and tools");
    let expected = [
        note("shape h"),
        Piece::Verbatim("Be good.".into()),
        note("tool Bash"),
        Piece::Verbatim("Runs".into()),
        other("Bash: definition", json!({ "schema": {} })),
        other("shape", json!({ "more": 1 })),
    ];
    assert_eq!(pieces, expected);
    let sent = json!({ "hash": "b", "message": { "role": "user", "content": "Go." } });
    let (heading, pieces) = line("api-request-blob", &sent, &mut calls);
    assert_eq!(heading, "context sent · user");
    assert_eq!(pieces, [note("blob b"), Piece::Verbatim("Go.".into())]);
    let asked = json!({ "querySource": "main", "params": { "model": "m-1" } });
    let (heading, pieces) = line("api-request", &asked, &mut calls);
    assert_eq!(heading, "request sent · main · m-1");
    let fields = other("fields", json!({ "params": { "model": "m-1" } }));
    assert_eq!(pieces, [fields]);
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
    ];
    assert_eq!(Pieces::antigravity(&reply).0, expected);
    let given = json!({ "type": "GENERIC", "status": "ERROR", "content": "no" });
    let pieces = Pieces::antigravity(&given).0;
    let [Piece::Result {
        is_error: true,
        parts,
        ..
    }, rest] = pieces.as_slice()
    else {
        panic!("{pieces:?}")
    };
    assert_eq!(parts.as_slice(), [Given::Text("no".into())]);
    assert_eq!(rest, &other("fields", json!({ "status": "ERROR" })));
}
