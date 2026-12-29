use super::*;

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_798_286_400 + secs, 0).unwrap()
}

fn session(key: &str) -> SessionName {
    SessionName::parse(&format!("claude_code/{key}")).unwrap()
}

fn piece(id: &str, secs: i64, written: u64) -> Fact {
    Fact::Reply(Piece {
        id: id.into(),
        at: at(secs),
        helper: None,
        model: Some("m-1".into()),
        effort: None,
        folders: Vec::new(),
        branch: None,
        tokens: Tokens {
            written,
            ..Tokens::default()
        },
        wrote: Wrote {
            chars: written,
            called: written == 20,
            thought: None,
        },
        ends_turn: written == 30,
    })
}

fn line(mark: u128, secs: i64, facts: Vec<Fact>) -> Line {
    Line {
        mark: Some(mark),
        at: Some(at(secs)),
        step: None,
        whos: Whos::default(),
        facts,
    }
}

fn done(secs: i64) -> Done {
    Done {
        at: at(secs),
        chars: 1,
        error: None,
        cargo: None,
        pytest: None,
        edit: None,
        printed: None,
        heard: Heard::default(),
        row: crate::made::row(),
    }
}

fn asked(reply: &str, secs: i64) -> Asked {
    Asked {
        reply: reply.into(),
        at: at(secs),
        place: None,
        tool: "Bash".into(),
        act: Act::Run,
        said: None,
        command: None,
        file: None,
        did: Did::default(),
    }
}

/// The lines of one reply of three blocks, its call and its result.
fn lines() -> Vec<Line> {
    vec![
        line(
            1,
            0,
            vec![Fact::Turn(at(0), "go".into()), Fact::Prompted(None, at(0))],
        ),
        line(2, 5, vec![piece("r1", 5, 10)]),
        line(3, 7, vec![piece("r1", 7, 30)]),
        line(
            4,
            9,
            vec![piece("r1", 9, 20), Fact::Asked("t1".into(), asked("r1", 9))],
        ),
        line(
            5,
            12,
            vec![
                Fact::Done("t1".into(), done(12)),
                Fact::Prompted(None, at(12)),
            ],
        ),
    ]
}

fn held(lines: Vec<Line>) -> Facts {
    let mut facts = Facts::default();
    for line in lines {
        facts.put(&session("a"), line);
    }
    facts
}

#[test]
fn a_reply_of_several_blocks_is_one_with_its_largest_count() {
    let facts = held(lines());
    let (_, held) = facts.sessions().next().unwrap();
    let reply = &held.replies["r1"];
    assert_eq!(
        (reply.piece.at, reply.last, reply.piece.tokens.written),
        (at(5), at(9), 30)
    );
    assert!(reply.piece.ends_turn);
    // What its three lines wrote, together.
    let wrote = Wrote {
        chars: 60,
        called: true,
        thought: None,
    };
    assert_eq!(reply.piece.wrote, wrote);
    assert!(held.calls["t1"].asked.is_some() && held.calls["t1"].done.is_some());
    assert_eq!(held.last, Some(at(12)));
}

#[test]
fn the_facts_are_the_same_in_whatever_order_and_batches_the_lines_come() {
    let whole = held(lines());
    let mut turned = lines();
    turned.reverse();
    assert_eq!(held(turned), whole);
    for cut in 0..5 {
        let mut parts = lines();
        parts.rotate_left(cut);
        assert_eq!(held(parts), whole, "begun at {cut}");
    }
}

#[test]
fn a_line_that_is_there_twice_counts_once_and_is_said() {
    let mut twice = lines();
    twice.extend(lines());
    let facts = held(twice);
    assert_eq!(facts.aside.twice, 5);
    let once = held(lines());
    assert_eq!(
        facts.sessions().collect::<Vec<_>>(),
        once.sessions().collect::<Vec<_>>()
    );
}

#[test]
fn a_reply_in_two_sessions_is_the_one_that_had_it_first() {
    let mut facts = held(lines());
    facts.put(
        &session("b"),
        line(
            9,
            9,
            vec![piece("r1", 9, 99), Fact::Asked("t1".into(), asked("r1", 9))],
        ),
    );
    let other = facts
        .sessions()
        .find(|(name, _)| **name == session("b"))
        .unwrap()
        .1;
    assert!(other.replies.is_empty() && other.calls.is_empty());
    assert_eq!(
        facts.sessions().next().unwrap().1.replies["r1"]
            .piece
            .tokens
            .written,
        30
    );
}

#[test]
fn what_is_older_than_the_window_goes() {
    let mut facts = held(lines());
    facts.put(&session("b"), line(10, 100, vec![piece("r2", 100, 1)]));
    facts.forget(at(12));
    let names: Vec<String> = facts.sessions().map(|(name, _)| name.to_string()).collect();
    assert_eq!(names, ["claude_code/a", "claude_code/b"]);
    let first = facts.sessions().next().unwrap().1;
    assert!(first.replies.is_empty() && first.turns.is_empty());
    assert!(
        first.calls.contains_key("t1"),
        "its result is inside the window"
    );
    facts.forget(at(13));
    assert_eq!(facts.sessions().count(), 1);
}

#[test]
fn a_message_that_is_no_line_of_a_reply_is_one_of_its_own() {
    let mut facts = Facts::default();
    let of = |mark, secs, facts| line(mark, secs, facts).of_a_message();
    let all = [
        of(1, 0, vec![Fact::Turn(at(0), "go".into())]),
        of(2, 5, vec![piece("r1", 5, 10)]),
        of(3, 7, Vec::new()),
        of(4, 7, Vec::new()),
        of(4, 7, Vec::new()),
    ];
    for one in all {
        facts.put(&session("a"), one);
    }
    let counted = |facts: &Facts| facts.sessions().next().unwrap().1.messages.clone();
    assert_eq!(counted(&facts), BTreeMap::from([(at(0), 1), (at(7), 2)]));
    facts.forget(at(1));
    assert_eq!(counted(&facts), BTreeMap::from([(at(7), 2)]));
}

#[test]
fn a_name_of_another_form_is_no_session() {
    for name in ["claude_code", "/a", "a/", ""] {
        assert_eq!(SessionName::parse(name), None, "{name}");
    }
    assert_eq!(SessionName::parse("a/b/c").unwrap().to_string(), "a/b/c");
}

#[test]
fn what_is_held_begins_on_the_day_of_the_first_line_or_row() {
    let zone = crate::made::zone();
    let midnight = |secs: i64| zone.start_of(zone.day(at(secs)));
    let from = |facts: &Facts, days| facts.from(zone, at(0), days);
    let day = 86_400;
    let mut facts = Facts::default();
    let window = crate::time::window(zone, at(0), 30);
    assert_eq!(from(&facts, 30), window, "nothing is read yet");
    facts.put(&session("a"), line(1, -5 * day, Vec::new()));
    facts.put(&session("a"), line(2, -4 * day, Vec::new()));
    assert_eq!(from(&facts, 30), midnight(-5 * day));
    facts.rows.add(at(-9 * day), "message");
    assert_eq!(from(&facts, 30), midnight(-9 * day), "a row counts too");
    let two = crate::time::window(zone, at(0), 2);
    assert_eq!(from(&facts, 2), two, "never more days than asked for");
    facts.forget(two);
    assert_eq!(
        from(&facts, 30),
        midnight(-2 * day),
        "what is let go is gone"
    );
}
