use super::*;
use serde_json::json;

#[test]
fn a_file_is_its_content_and_every_other_field() {
    let line = json!({ "kind": "file", "file": "/p/a", "line": { "path": "a", "bytes": 2, "content": "hi" } });
    let (heading, pieces) = kept("file", &line).expect("a file");
    assert_eq!(heading, "file · a");
    let rest = json!({ "kind": "file", "file": "/p/a", "line": { "path": "a", "bytes": 2 } });
    let content = Piece::File {
        text: "hi".into(),
        is_text: true,
    };
    assert_eq!(pieces, [content, Piece::Record(rest)]);
}

#[test]
fn a_note_is_written_whole_and_a_line_of_the_agent_is_none_of_these() {
    let line = json!({ "saved_offset": 9 });
    let (heading, pieces) = kept("transcript_replaced", &line).expect("a note");
    assert_eq!((&*heading, pieces.len()), ("transcript_replaced", 1));
    assert!(matches!(&pieces[0], Piece::Other { json, .. } if *json == line));
    for kind in ["file", "system"] {
        assert!(kept(kind, &json!({ "type": kind })).is_none());
    }
}
