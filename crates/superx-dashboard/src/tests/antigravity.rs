use super::*;
use crate::facts::Tests;
use chrono::{DateTime, Utc};
use serde_json::json;

const AT: &str = "2026-12-26T12:00:00Z";

fn signs() -> Signs {
    crate::made::fallbacks().signs
}

fn at() -> DateTime<Utc> {
    AT.parse().unwrap()
}

fn session() -> SessionName {
    SessionName::parse("antigravity/c1").unwrap()
}

fn row() -> Uuid {
    "00000000-0000-0000-0000-000000000007".parse().unwrap()
}

fn line(kind: &str, step: i64, more: impl Into<Json>) -> Line {
    let mut line = json!({ "type": kind, "step_index": step, "source": "MODEL", "status": "DONE", "created_at": AT });
    let fields = line.as_object_mut().unwrap();
    fields.extend(more.into().as_object().unwrap().clone());
    read(&session(), &line.to_string(), row(), &signs()).unwrap()
}

fn planner(more: impl Into<Json>) -> Line {
    let mut fields = json!({ "model": "gemini-4-argon-medium", "input_tokens": 20, "cache_read_tokens": 900, "output_tokens": 30 });
    fields
        .as_object_mut()
        .unwrap()
        .extend(more.into().as_object().unwrap().clone());
    line("PLANNER_RESPONSE", 4, fields)
}

fn piece(line: &Line) -> &Piece {
    match line.facts.first() {
        Some(Fact::Reply(piece)) => piece,
        other => panic!("a reply, not {other:?}"),
    }
}

#[test]
fn a_reply_says_what_it_wrote_for_the_size_of_a_token() {
    let wrote = |more: Json| piece(&planner(more)).wrote;
    let text = wrote(json!({ "content": "tail€" }));
    assert_eq!(
        (text.chars, text.called, text.thought),
        (5, false, Some(false))
    );
    let call = json!({ "name": "run_command", "args": { "CommandLine": "ls" } });
    let called = wrote(json!({ "content": "ok", "tool_calls": [call] }));
    assert_eq!((called.chars, called.called), (2, true));
    // These lines keep the text of thinking and do not count its tokens.
    assert_eq!(wrote(json!({ "thinking": "hm" })).thought, Some(true));
    assert_eq!(wrote(json!({ "thinking": "" })).thought, Some(false));
    assert_eq!(wrote(json!({ "thinking": null })).thought, Some(false));
}

#[test]
fn a_reply_says_its_model_its_effort_and_what_it_took() {
    let line = planner(json!({}));
    let piece = piece(&line);
    assert_eq!(
        (piece.model.as_deref(), piece.effort.as_deref()),
        (Some("gemini-4-argon"), Some("medium"))
    );
    let tokens = Tokens {
        new: 20,
        cached: 900,
        written: 30,
        ..Tokens::default()
    };
    assert_eq!(piece.tokens, tokens);
    assert_eq!(tokens.thinking, None, "not captured is not nothing");
    assert_eq!(
        piece.wrote,
        Wrote {
            chars: 0,
            called: false,
            thought: Some(false)
        }
    );
    assert!(piece.ends_turn, "a reply without a call hands over");
    let other = planner(json!({ "model": "gemini-3.8-flash" }));
    let Some(Fact::Reply(other)) = other.facts.first() else {
        panic!("a reply")
    };
    assert_eq!(
        (other.model.as_deref(), other.effort.as_deref()),
        (Some("gemini-3.8-flash"), None)
    );
}

#[test]
fn a_reply_without_a_model_and_without_tokens_is_none() {
    assert!(line("PLANNER_RESPONSE", 4, json!({ "content": "x" }))
        .facts
        .is_empty());
}

#[test]
fn a_calls_paths_say_where_it_worked() {
    let line = planner(json!({ "tool_calls": [
        { "name": "run_command", "args": { "CommandLine": "cd /w/kite && ls /w/kite/src;cat 'x' //no /one", "toolSummary": "\"Look\"" } },
        { "name": "edit_file", "args": { "Path": "/w/kite/src/a.rs", "Target": "y" } },
    ] }));
    let Some(Fact::Reply(piece)) = line.facts.first() else {
        panic!("a reply")
    };
    let folders: Vec<&str> = piece.folders.iter().map(|f| &**f).collect();
    assert_eq!(folders, ["/w/kite", "/w/kite/src", "/w/kite/src/a.rs"]);
    assert!(!piece.ends_turn);
    let asked: Vec<&Asked> = line
        .facts
        .iter()
        .filter_map(|f| {
            if let Fact::Asked(_, a) = f {
                Some(a)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(asked.len(), 2);
    assert_eq!(
        (asked[0].act, asked[0].said.as_deref(), asked[0].place),
        (Act::Run, Some("Look"), Some((4, 0)))
    );
    assert_eq!(
        (asked[1].act, asked[1].file.as_deref(), asked[1].place),
        (Act::Edit, Some("/w/kite/src/a.rs"), Some((4, 1)))
    );
}

#[test]
fn a_checkpoint_empties_the_context_and_is_a_reply_of_no_named_model() {
    let line = line(
        "CHECKPOINT",
        9,
        json!({ "input_tokens": 5, "cache_read_tokens": 6, "output_tokens": 7, "content": "so far" }),
    );
    let piece = piece(&line);
    assert_eq!(
        (
            piece.model.as_deref(),
            piece.tokens.written,
            piece.ends_turn
        ),
        (None, 7, false)
    );
    // Its content is the summary the context is emptied to, not text it wrote.
    assert_eq!(piece.wrote.chars, 0);
    assert_eq!(
        line.facts.last(),
        Some(&Fact::Mark(at(), Mark::Emptied(None)))
    );
}

#[test]
fn a_turn_is_what_stands_inside_the_request() {
    let asked = Fact::Prompted(None, at());
    let turn = |content: &str| line("USER_INPUT", 1, json!({ "content": content })).facts;
    let whole = turn(
        "<USER_REQUEST>\nbuild it\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>",
    );
    assert_eq!(whole, [asked.clone(), Fact::Turn(at(), "build it".into())]);
    assert_eq!(turn("build it"), whole);
    assert_eq!(
        turn("<USER_REQUEST>/clear</USER_REQUEST>"),
        [asked],
        "a command of the program is no turn"
    );
}

#[test]
fn a_result_is_held_by_its_place_and_a_line_still_running_holds_it_without_one() {
    let running = line(
        "GENERIC",
        5,
        json!({ "status": "RUNNING", "content": "so far" }),
    );
    let begun = running.at.expect("a time");
    assert_eq!(running.facts, [Fact::Loose(5, Given::Running(begun))]);
    let done = line("GENERIC", 5, json!({ "content": "3 passed; 1 failed" }));
    assert_ne!(running.mark, done.mark, "the later line counts");
    let [Fact::Prompted(..), Fact::Loose(5, Given::Final(held))] = done.facts.as_slice() else {
        panic!("{done:?}")
    };
    assert_eq!(
        (held.chars, &held.error, held.cargo),
        (
            18,
            &None,
            Some(Tests {
                passed: 3,
                failed: 1
            })
        )
    );
    let failed = line(
        "GENERIC",
        6,
        json!({ "status": "ERROR", "content": "no", "error": "no" }),
    );
    assert!(
        matches!(failed.facts.last(), Some(Fact::Loose(6, Given::Final(held))) if held.error.is_some())
    );
}

#[test]
fn the_same_line_has_the_same_mark_and_another_session_another() {
    assert_eq!(
        planner(json!({})).mark,
        planner(json!({ "content": "cut short" })).mark
    );
    let text = json!({ "type": "SYSTEM_MESSAGE", "step_index": 4, "created_at": AT }).to_string();
    let of = |name: &str| {
        read(&SessionName::parse(name).unwrap(), &text, row(), &signs())
            .unwrap()
            .mark
    };
    assert_ne!(of("antigravity/c1"), of("antigravity/c2"));
}

#[test]
fn a_line_that_is_not_whole_is_not_read() {
    for text in [
        "{\"type\":\"GENERIC\"",
        "{}",
        "{\"type\":\"GENERIC\",\"step_index\":1}",
    ] {
        assert_eq!(
            read(&session(), text, row(), &signs()),
            Err(NotRead::Form),
            "{text}"
        );
    }
}

#[test]
fn a_call_says_the_lines_it_puts_in_and_takes_out() {
    let of = |name: &str, args: Json| {
        let calls = json!({ "tool_calls": [{ "name": name, "args": args }] });
        match planner(calls).facts.get(1) {
            Some(Fact::Asked(_, asked)) => asked.did.clone(),
            other => panic!("a call, not {other:?}"),
        }
    };
    let edit = |added, replaced| {
        Some(Edit {
            added,
            replaced: Some(replaced),
        })
    };
    let written = of("write_file", json!({ "Path": "/w/a", "Content": "a\nb" }));
    assert_eq!(written.edit, edit(2, 0));
    let changed = json!({ "Path": "/w/a", "Target": "a\nb\nc", "Replacement": "d" });
    assert_eq!(of("edit_file", changed).edit, edit(1, 3));
    assert_eq!(of("read_file", json!({ "Path": "/w/a" })), Did::default());
    let ran = of(
        "run_command",
        json!({ "CommandLine": "cd /w/kite && cargo test" }),
    );
    assert!(ran.shell.unwrap().verifies);
}
