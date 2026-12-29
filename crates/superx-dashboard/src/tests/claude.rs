use super::*;
use crate::facts::Tests;
use serde_json::json;

const AT: &str = "2026-12-26T12:00:00.500Z";

fn at() -> DateTime<Utc> {
    AT.parse().unwrap()
}

/// A line of `kind` with the fields every line has, `more` over them.
fn line(kind: &str, more: impl Into<Json>) -> String {
    let mut line = json!({
        "type": kind, "uuid": "0193f0a0-0000-7000-8000-000000000001", "timestamp": AT,
        "isSidechain": false, "cwd": "/w/kite", "gitBranch": "feat/12-tail", "effort": "high",
    });
    let fields = line.as_object_mut().unwrap();
    fields.extend(more.into().as_object().unwrap().clone());
    line.to_string()
}

fn signs() -> Signs {
    crate::made::fallbacks().signs
}

fn row() -> Uuid {
    uuid_of(7)
}

fn uuid_of(n: u128) -> Uuid {
    format!("{:032x}", n).parse().unwrap()
}

fn facts(kind: &str, more: impl Into<Json>) -> Vec<Fact> {
    read(&line(kind, more), row(), &signs()).unwrap().facts
}

fn message(more: impl Into<Json>) -> Json {
    let mut message = json!({ "id": "msg_1", "model": "claude-opus-5-6", "stop_reason": "tool_use",
        "usage": { "input_tokens": 3, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 50,
            "cache_creation": { "ephemeral_5m_input_tokens": 20, "ephemeral_1h_input_tokens": 30 },
            "output_tokens": 40, "output_tokens_details": { "thinking_tokens": 25 } },
        "content": [] });
    let fields = message.as_object_mut().unwrap();
    fields.extend(more.into().as_object().unwrap().clone());
    json!({ "message": message })
}

#[test]
fn a_block_of_a_reply_says_who_wrote_it_and_what_it_took() {
    let said = facts("assistant", message(json!({})));
    let [Fact::Reply(piece)] = said.as_slice() else {
        panic!("one reply, not {said:?}")
    };
    let wanted = Piece {
        id: "msg_1".into(),
        at: at(),
        helper: None,
        model: Some("claude-opus-5-6".into()),
        effort: Some("high".into()),
        folders: vec!["/w/kite".into()],
        branch: Some("feat/12-tail".into()),
        tokens: Tokens {
            new: 3,
            cached: 1000,
            stored_hour: 30,
            stored_five: 20,
            written: 40,
            thinking: Some(25),
        },
        wrote: Wrote::default(),
        ends_turn: false,
    };
    assert_eq!(piece, &wanted);
    assert_eq!((piece.tokens.read(), piece.tokens.stored()), (1053, 50));
    for why in ENDS_TURN {
        let said = facts("assistant", message(json!({ "stop_reason": why })));
        assert!(
            matches!(&said[0], Fact::Reply(piece) if piece.ends_turn),
            "{why}"
        );
    }
}

#[test]
fn a_block_says_what_the_reply_wrote_for_the_size_of_a_token() {
    let wrote = |block: Json| {
        let said = facts("assistant", message(json!({ "content": [block] })));
        match said.first() {
            Some(Fact::Reply(piece)) => piece.wrote,
            other => panic!("a reply, not {other:?}"),
        }
    };
    // Characters, not bytes: four letters and a sign of three bytes.
    let text = wrote(json!({ "type": "text", "text": "tail€" }));
    assert_eq!((text.chars, text.called, text.thought), (5, false, None));
    let call = wrote(json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": {} }));
    assert_eq!((call.chars, call.called), (0, true));
    // Thinking is no text of the reply: its tokens are in the usage.
    let thinking = wrote(json!({ "type": "thinking", "thinking": "hm", "text": "hm" }));
    assert_eq!((thinking.chars, thinking.called), (0, false));
    // A reply whose content is its text, without blocks.
    let said = facts("assistant", message(json!({ "content": "tail" })));
    assert!(matches!(&said[0], Fact::Reply(piece) if piece.wrote.chars == 4));
}

#[test]
fn a_synthetic_reply_and_one_without_an_id_are_none() {
    assert!(facts("assistant", message(json!({ "model": "<synthetic>" }))).is_empty());
    assert!(facts("assistant", message(json!({ "id": null }))).is_empty());
}

#[test]
fn a_helper_agent_has_its_own_name_and_no_turns() {
    let mut more = message(json!({}));
    more["isSidechain"] = json!(true);
    more["agentId"] = json!("a1");
    more["gitBranch"] = json!("HEAD");
    let said = facts("assistant", more);
    assert!(
        matches!(&said[0], Fact::Reply(p) if p.helper.as_deref() == Some("a1") && p.branch.is_none())
    );
    let said = facts(
        "user",
        json!({ "isSidechain": true, "agentId": "a1", "origin": { "kind": "human" }, "message": { "content": "go" } }),
    );
    assert_eq!(said, [Fact::Prompted(Some("a1".into()), at())]);
}

#[test]
fn a_call_is_named_by_what_it_does_and_how_it_is_described() {
    let call = |name: &str, input: &Json| {
        let block = json!({ "type": "tool_use", "id": "t1", "name": name, "input": input });
        let said = facts("assistant", message(json!({ "content": [block] })));
        match said.get(1) {
            Some(Fact::Asked(id, asked)) if &**id == "t1" => asked.clone(),
            other => panic!("a call, not {other:?}"),
        }
    };
    let run = call(
        "Bash",
        &json!({ "command": "cargo test", "description": "Run the tests" }),
    );
    assert_eq!(
        (run.act, run.command.as_deref(), run.said.as_deref()),
        (Act::Run, Some("cargo test"), Some("Run the tests"))
    );
    let edit = call(
        "Edit",
        &json!({ "file_path": "/w/kite/a.rs", "old_string": "x" }),
    );
    assert_eq!(
        (edit.act, edit.file.as_deref()),
        (Act::Edit, Some("/w/kite/a.rs"))
    );
    let find = call(
        "Grep",
        &json!({ "pattern": "fn", "query": { "not": "a text" } }),
    );
    assert_eq!(
        (find.act, find.said.as_deref(), &*find.tool),
        (Act::Other, Some("fn"), "Grep")
    );
}

#[test]
fn both_forms_of_a_turn_are_turns_and_what_only_stands_there_is_none() {
    let turn = |text: &str| Fact::Turn(at(), text.into());
    let asked = Fact::Prompted(None, at());
    let typed = json!({ "promptSource": "typed", "message": { "content": "build it" } });
    assert_eq!(facts("user", typed), [asked.clone(), turn("build it")]);
    let blocks = json!({ "origin": { "kind": "human" }, "message": { "content": [
        { "type": "image", "source": {} }, { "type": "text", "text": "this" }, { "type": "text", "text": "one" }] } });
    let seen = Fact::Mark(at(), Mark::Attached);
    assert_eq!(
        facts("user", blocks),
        [asked.clone(), seen.clone(), turn("this one")]
    );
    let picture =
        json!({ "origin": { "kind": "human" }, "message": { "content": [{ "type": "image" }] } });
    assert_eq!(facts("user", picture), [asked.clone(), seen, turn(PICTURE)]);
    let queued = |over: &Json| {
        let mut sent =
            json!({ "type": "queued_command", "commandMode": "prompt", "prompt": "and this" });
        sent.as_object_mut()
            .unwrap()
            .extend(over.as_object().unwrap().clone());
        facts("attachment", json!({ "attachment": sent }))
    };
    let both = [turn("and this"), asked.clone()];
    assert_eq!(queued(&json!({})), both);
    assert_eq!(
        queued(
            &json!({ "origin": { "kind": "human" }, "prompt": [{ "type": "text", "text": "and this" }] })
        ),
        both
    );
    for none in [
        json!({ "origin": { "kind": "task-notification" } }),
        json!({ "isMeta": true }),
        json!({ "commandMode": "task-notification" }),
        json!({ "type": "todo" }),
    ] {
        assert!(queued(&none).is_empty(), "{none}");
    }
    for none in [
        json!({ "origin": { "kind": "task-notification" }, "promptSource": "typed" }),
        json!({ "promptSource": "system" }),
        json!({}),
        json!({ "promptSource": "typed", "isMeta": true }),
        json!({ "promptSource": "typed", "isCompactSummary": true }),
        json!({ "promptSource": "typed", "message": { "content": "This session is being continued from" } }),
    ] {
        let mut more = json!({ "message": { "content": "text" } });
        more.as_object_mut()
            .unwrap()
            .extend(none.as_object().unwrap().clone());
        assert_eq!(facts("user", more), std::slice::from_ref(&asked), "{none}");
    }
}

#[test]
fn a_stop_is_the_operators_and_no_turn() {
    let more = json!({ "origin": { "kind": "human" }, "message": { "content": [
        { "type": "text", "text": "[Request interrupted by user for tool use]" }] } });
    assert_eq!(
        facts("user", more),
        [Fact::Prompted(None, at()), Fact::Stopped(at())]
    );
}

fn result(text: impl Into<Json>, is_error: bool) -> Done {
    let block = json!({ "type": "tool_result", "tool_use_id": "t1", "content": text.into(), "is_error": is_error });
    let more = json!({ "promptSource": "typed", "message": { "content": [block] } });
    match facts("user", more).as_slice() {
        [Fact::Prompted(..), Fact::Done(id, done)] if &**id == "t1" => done.clone(),
        other => panic!("a result and no turn, not {other:?}"),
    }
}

#[test]
fn a_result_says_how_long_it_is_whether_it_failed_and_where_it_is_held() {
    let fine = result(
        json!([{ "type": "text", "text": "é😀" }, { "type": "image" }]),
        false,
    );
    assert_eq!((fine.chars, fine.error, fine.row), (2, None, row()));
    let failed = result(json!("Exit code 1\nwhat was said"), true);
    assert_eq!(failed.chars, 25);
    assert_eq!(failed.error.as_deref(), Some("Exit code 1"));
}

#[test]
fn the_tests_of_a_result_are_summed() {
    let two = "test result: ok. 22 passed; 0 failed; 1 ignored\n…\ntest result: FAILED. 45 passed; 1 failed; 0";
    let done = result(json!(two), false);
    assert_eq!(
        done.cargo,
        Some(Tests {
            passed: 67,
            failed: 1
        })
    );
    let py = result(json!("=== 3 failed, 55 passed in 2.1s ==="), false);
    assert_eq!(
        (py.cargo, py.pytest),
        (
            None,
            Some(Tests {
                passed: 55,
                failed: 3
            })
        )
    );
    let none = result(json!("the tests passed; none failed"), false);
    assert_eq!((none.cargo, none.pytest), (None, None));
}

#[test]
fn an_emptied_context_and_a_pull_request() {
    assert_eq!(
        facts("system", json!({ "subtype": "compact_boundary" })),
        [Fact::Mark(at(), Mark::Emptied(None))]
    );
    assert!(facts("system", json!({ "subtype": "turn_duration" })).is_empty());
    let link =
        json!({ "type": "pr-link", "timestamp": AT, "prRepository": "o/kite", "prNumber": 12 });
    let line = read(&link.to_string(), row(), &signs()).unwrap();
    assert_eq!(line.facts, [Fact::Pull("o/kite".into(), 12)]);
    assert_eq!(line.mark, None);
}

#[test]
fn a_line_cut_in_half_or_without_its_time_is_not_read() {
    let whole = line("assistant", message(json!({})));
    let half = whole.split_at(whole.len() / 2).0;
    assert_eq!(read(half, row(), &signs()), Err(NotRead::Form));
    let mut more = message(json!({}));
    more["timestamp"] = Json::Null;
    assert_eq!(
        read(&line("assistant", more), row(), &signs()),
        Err(NotRead::Time)
    );
}

#[test]
fn a_call_says_what_it_changes_and_its_answer_what_was_recorded() {
    let block = json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "cat > a.rs <<E\nx\nE" } });
    let mut more = message(json!({ "content": [block] }));
    more["cwd"] = json!("/w/kite");
    let said = facts("assistant", more);
    let Some(Fact::Asked(_, asked)) = said.get(1) else {
        panic!("a call");
    };
    let shell = asked.did.shell.as_ref().unwrap();
    let written = &shell.writes.as_ref().unwrap()[0];
    assert_eq!(written.file.as_deref(), Some("/w/kite/a.rs"));
    let answer = |results: usize| {
        let one = |n| json!({ "type": "tool_result", "tool_use_id": format!("t{n}"), "content": "[main 5e6f7a8] a" });
        let blocks: Vec<Json> = (0..results).map(one).collect();
        let recorded = json!({ "structuredPatch": [{ "lines": ["+a", "-b", "-c"] }] });
        let said = facts(
            "user",
            json!({ "toolUseResult": recorded, "message": { "content": blocks } }),
        );
        match said.get(1) {
            Some(Fact::Done(_, done)) => done.clone(),
            other => panic!("a result, not {other:?}"),
        }
    };
    let one = answer(1);
    let edit = crate::did::Edit {
        added: 1,
        replaced: Some(2),
    };
    assert_eq!(one.edit, Some(edit));
    assert_eq!(one.printed.unwrap().commit.as_deref(), Some("5e6f7a8"));
    assert_eq!(answer(2).edit, None, "of which of the two is not said");
}
