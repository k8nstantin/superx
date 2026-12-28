use super::*;
use crate::made::fallbacks;
use crate::shown::{taken, Part, Source};
use serde_json::json;

fn parts(kind: &str, more: Json) -> Vec<Part> {
    let mut line = json!({ "type": kind, "step_index": 1, "created_at": "2026-12-26T12:00:00Z" });
    let Json::Object(more) = more else {
        panic!("the fields are an object")
    };
    line.as_object_mut().unwrap().extend(more);
    let source = Source {
        agent: "antigravity",
        kind: None,
        is_talk: true,
    };
    taken(Some(&line.to_string()), source, &fallbacks().refusals, None).parts
}

fn whos(parts: &[Part]) -> Vec<(Who, &str)> {
    parts
        .iter()
        .map(|part| (part.who, &*part.words.text))
        .collect()
}

#[test]
fn a_turn_is_the_operators_words_and_what_was_put_around_them_is_kept() {
    let plain = parts("USER_INPUT", json!({ "content": "Go on." }));
    assert_eq!(whos(&plain), [(Who::You, "Go on.")]);
    let content = "<USER_REQUEST>\nGo on.\n</USER_REQUEST>\n<META>x</META>";
    let around = parts("USER_INPUT", json!({ "content": content }));
    assert_eq!(
        whos(&around),
        [(Who::You, "Go on."), (Who::Program, content)]
    );
}

#[test]
fn a_reply_shows_what_it_thought_wrote_and_called() {
    let reply = parts(
        "PLANNER_RESPONSE",
        json!({ "content": "I look.", "thinking": "Hm.",
        "tool_calls": [{ "name": "view", "args": { "Path": "\"a.rs\"", "Lines": 3 } }] }),
    );
    let first: Vec<_> = whos(&reply).into_iter().take(2).collect();
    assert_eq!(first, [(Who::Thought, "Hm."), (Who::Wrote, "I look.")]);
    assert_eq!(reply[2].name.as_deref(), Some("view"));
    assert_eq!(reply[2].said.as_deref(), Some("a.rs"));
    assert_eq!(reply[2].fields.len(), 2);
}

#[test]
fn an_answer_a_failure_an_emptied_context_and_any_other_line_have_their_signs() {
    let given = parts("GENERIC", json!({ "content": "done", "status": "DONE" }));
    assert_eq!(whos(&given), [(Who::Answered, "done")]);
    let failed = parts("GENERIC", json!({ "content": "no", "status": "ERROR" }));
    assert_eq!(whos(&failed), [(Who::Failed, "no")]);
    let emptied = parts("CHECKPOINT", json!({ "content": "So far" }));
    assert_eq!(
        whos(&emptied),
        [(Who::Emptied, ""), (Who::Carried, "So far")]
    );
    let other = parts("EPHEMERAL", json!({ "content": "x" }));
    assert_eq!(other[0].who, Who::Program);
    assert_eq!(other[0].said.as_deref(), Some("EPHEMERAL"));
    assert!(other[0].words.text.contains("\"content\":\"x\""));
}
