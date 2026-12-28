use super::*;
use crate::did::{Did, Edit, Printed, Shell, Texts};
use crate::facts::{Asked, Done, Fact};
use crate::front::doing::Doing;
use crate::front::now::NowRow;
use crate::made::{asked, at, done, on, zone, Made};
use crate::states::State;

fn page_at(made: &Made, secs: i64, range: Range) -> Status {
    let clock = (at(secs), zone());
    let going = Going::default();
    let read = (&made.facts, &going);
    status(clock, read, &made.outside, &made.params, range)
}

fn rows(made: &Made) -> Vec<NowRow> {
    page_at(made, 0, Range::Day).now.rows
}

/// The one row of a world with one session.
fn row(made: &Made) -> NowRow {
    let mut rows = rows(made);
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

/// A call of the tool `tool` that puts lines into a file and takes some out.
fn edit(tool: &str, file: &str, secs: i64, (added, replaced): (u64, Option<u64>)) -> Asked {
    Asked {
        tool: tool.into(),
        command: None,
        file: Some(file.into()),
        did: Did {
            texts: Texts::default(),
            edit: Some(Edit { added, replaced }),
            shell: None,
        },
        ..asked("r1", secs, "")
    }
}

/// A command run in `/w/kite`.
fn run(secs: i64, command: &str) -> Asked {
    Asked {
        did: Did {
            texts: Texts::default(),
            edit: None,
            shell: Some(Box::new(Shell::of(command, Some("/w/kite")))),
        },
        ..asked("r1", secs, command)
    }
}

fn use_of(tool: &str, secs: i64, file: Option<&str>) -> Asked {
    Asked {
        tool: tool.into(),
        command: None,
        file: file.map(Into::into),
        ..asked("r1", secs, "")
    }
}

fn failed(secs: i64, said: &str) -> Done {
    Done {
        error: Some(said.into()),
        ..done(secs)
    }
}

const REFUSED: &str = "The user doesn't want to proceed with this tool use. More.";

/// One session at work in the product `kite`, its one reply a minute ago.
fn at_work() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -60), on("kite", "7-tail"));
    made
}

/// The session `at_work` after these calls, each with a result.
fn after(calls: Vec<Asked>) -> NowRow {
    let mut made = at_work();
    for (n, call) in calls.into_iter().enumerate() {
        made.call("one", &format!("c{n}"), call, Some(done(-30)));
    }
    row(&made)
}

fn names(row: &NowRow) -> Vec<&str> {
    row.files.iter().map(|file| file.name.as_str()).collect()
}

/// Every column of one session, worked out by hand. From
/// `cockpit_instruments_read_the_work`, `live_rows_carry_context_pressure` and
/// `a_live_row_carries_effort_and_both_halves_of_the_churn`.
fn worked_out() -> NowRow {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.turn("0a1b2c3d-more", -1_300, "build it");
    made.reply("0a1b2c3d-more", ("r1", -1_290), |piece| {
        on("kite", "7-tail")(piece);
        piece.tokens.new = 250_000;
        piece.tokens.written = 1_000;
        piece.tokens.thinking = Some(400);
    });
    let session = "0a1b2c3d-more";
    // Asked for: ten seconds after the turn. 10 in, 6 out.
    let first = edit("Edit", "/w/kite/a.rs", -1_290, (10, Some(6)));
    made.call(session, "c1", first, Some(done(-1_280)));
    // Not asked for: twenty minutes later. 5 in, 2 out.
    let second = edit("Edit", "/w/kite/a.rs", -100, (5, Some(2)));
    made.call(session, "c2", second, Some(done(-90)));
    let third = edit("Write", "/w/kite/a.rs", -80, (4, Some(0)));
    made.call(session, "c3", third, Some(done(-70)));
    let commit = Done {
        printed: Printed::of("[7-tail 5e6f7a8] four"),
        ..done(-65)
    };
    made.call(session, "c4", run(-66, "git commit -m four"), Some(commit));
    made.call(session, "c5", run(-50, "ls src/"), Some(failed(-40, "no")));
    row(&made)
}

#[test]
fn a_row_says_which_session_it_is_and_what_it_does() {
    let row = worked_out();
    assert_eq!((row.state, row.product.as_str()), (State::Running, "kite"));
    assert_eq!(row.key.as_deref(), Some("7"));
    assert_eq!(row.under, "7-tail · 0a1b2c3d");
    assert_eq!(row.hover, "Writing\n7, tail\n7-tail");
    assert_eq!(
        (row.model.as_str(), row.effort.as_deref()),
        ("Opus 5.6", Some("high"))
    );
    assert_eq!(
        (row.context, row.context_said.as_str()),
        (Some(0.25), "25%")
    );
    assert_eq!(row.doing, Doing::Writing, "the edits of its one reply");
    let files = names(&row);
    assert_eq!(files, ["src", "a.rs"]);
}

#[test]
fn a_row_says_what_came_of_its_session() {
    let row = worked_out();
    let shipped = row.shipped.expect("a commit");
    assert_eq!(
        (shipped.what.as_str(), shipped.ago.as_str()),
        ("commit 5e6f7a8", "1 m")
    );
    // 2 of the 8 lines taken out were its own idea; a.rs was written 3 times.
    assert_eq!(row.circling, "25% · 1");
    assert_eq!((row.added, row.removed), (19, 8));
    // One turn, one reply; results are not made as messages here.
    assert_eq!(row.messages, "1");
    assert_eq!(
        (row.written.short.as_str(), row.thinking.as_str()),
        ("1.0k", "40% thinking")
    );
    assert_eq!(row.thinking_at, Some(0.4));
    // 10 s of the model. Its first call is an edit, which may have waited for
    // a yes, so the time to the results is not counted as work.
    assert_eq!(row.time.whole, "10 s");
    assert_eq!(
        (row.fails, row.idle.as_str(), row.waits),
        (1, "40 s", false)
    );
}

/// From `a_live_session_is_doing_what_its_newest_call_does`,
/// `shell_inspection_counts_as_reading` and `a_refused_test_run_verified_nothing`.
#[test]
fn a_session_does_the_strongest_of_its_newest_calls() {
    let read = || use_of("Read", -50, Some("/w/kite/a.rs"));
    let test = || run(-50, "cargo test");
    let look = || run(-50, "cat src/a.rs");
    let write = || edit("Edit", "/w/kite/a.rs", -50, (1, Some(1)));
    let fetch = || use_of("WebFetch", -50, None);
    for (calls, wanted) in [
        (vec![read(), test()], Doing::Verifying),
        (vec![test(), read()], Doing::Verifying),
        (vec![read(), write()], Doing::Writing),
        (vec![fetch(), look()], Doing::Reading),
        (vec![fetch()], Doing::Working),
        (vec![run(-50, "sed -i 's/a/b/' a.rs")], Doing::Writing),
        (
            vec![run(-50, "cat > /tmp/n.md <<EOF\na\nEOF")],
            Doing::Working,
        ),
        (vec![run(-50, "cat a/b && git fetch")], Doing::Working),
        (vec![], Doing::Quiet),
    ] {
        assert_eq!(after(calls).doing, wanted);
    }
    let mut made = at_work();
    made.call("one", "t", test(), Some(failed(-40, REFUSED)));
    assert_eq!(row(&made).doing, Doing::Working, "it did not run");
    // The newest reply with calls says it, not an older one.
    made.reply("one", ("r2", -20), on("kite", "7-tail"));
    let newer = Asked {
        reply: "r2".into(),
        ..use_of("Read", -20, Some("/w/kite/a.rs"))
    };
    made.call("one", "n", newer, None);
    assert_eq!(row(&made).doing, Doing::Reading);
}

#[test]
fn without_a_call_it_thinks_or_is_quiet() {
    let mut made = Made::new();
    made.reply("one", ("r1", -9), |piece| piece.tokens.thinking = Some(1));
    assert_eq!(row(&made).doing, Doing::Thinking);
    made.reply("one", ("r2", -8), |piece| piece.ends_turn = true);
    let row = row(&made);
    assert_eq!((row.state, row.doing), (State::Paused, Doing::Quiet));
    assert!(row.waits, "its turn is over");
}

/// From `shell_edits_count_as_writing`, `the_walk_reads_what_a_call_actually_did`,
/// `a_shell_call_is_judged_file_by_file` and `lines_are_read_from_the_recorded_diff`.
#[test]
fn only_what_changed_the_work_is_counted() {
    let lines = |calls| {
        let row = after(calls);
        (row.added, row.removed)
    };
    let own = "/w/kite/.claude/worktrees/x/a.rs";
    let scratch = format!("{}x/a.rs", Made::new().params.scratch.begins[1]);
    for (call, wanted) in [
        (edit("Write", "/w/kite/a.rs", -50, (3, Some(0))), (3, 0)),
        (edit("Write", own, -50, (3, Some(0))), (3, 0)),
        (edit("Write", &scratch, -50, (3, Some(0))), (0, 0)),
        (
            edit("Write", "/h/.claude/memory/a.md", -50, (3, Some(0))),
            (0, 0),
        ),
        (edit("Other", "/w/kite/a.rs", -50, (3, Some(0))), (0, 0)),
        (run(-50, "cat > a.rs <<EOF\na\nb\nEOF"), (2, 0)),
        (run(-50, "cat > /tmp/a.rs <<EOF\na\nb\nEOF"), (0, 0)),
    ] {
        assert_eq!(lines(vec![call.clone()]), wanted, "{call:?}");
    }
    // What the agent recorded goes before what the call says.
    let mut made = at_work();
    let recorded = Done {
        edit: Some(Edit {
            added: 1,
            replaced: Some(0),
        }),
        ..done(-40)
    };
    let call = edit("Edit", "/w/kite/a.rs", -50, (4, Some(3)));
    made.call("one", "e", call.clone(), Some(recorded));
    // One that failed changed nothing; a command that was refused did not run.
    made.call("one", "f", call, Some(failed(-39, "not found")));
    let refused = run(-38, "cat > b.rs <<EOF\nx\nEOF");
    made.call("one", "g", refused, Some(failed(-37, REFUSED)));
    let row = row(&made);
    assert_eq!((row.added, row.removed), (1, 0));
    assert_eq!(names(&row), ["a.rs"]);
    assert_eq!(row.fails, 1, "a refusal is no failure");
}

/// From `churn_and_rework_signals` and
/// `steering_reads_in_edits_when_replaced_lines_are_unknown`.
#[test]
fn circling_is_what_nobody_asked_for() {
    let circling = |ago: i64, calls: Vec<Asked>| {
        let mut made = at_work();
        made.turn("one", -50 - ago, "go");
        for (n, call) in calls.into_iter().enumerate() {
            made.call("one", &format!("c{n}"), call, Some(done(-30)));
        }
        row(&made).circling
    };
    let edit = || edit("Edit", "/w/kite/a.rs", -50, (1, Some(4)));
    assert_eq!(circling(600, vec![edit()]), "—", "asked for, to the second");
    assert_eq!(circling(601, vec![edit()]), "100% · 0");
    assert_eq!(
        circling(600, vec![edit(), edit(), edit()]),
        "1",
        "it came back"
    );
    // No line is known to be taken out: edits are counted in their place.
    let in_place = || run(-50, "sed -i 's/a/b/' a.rs");
    assert_eq!(circling(601, vec![in_place()]), "100% · 0");
    assert_eq!(circling(1, vec![in_place()]), "—");
    // A file written whole is nothing written again.
    let whole = run(-50, "cat > a.rs <<EOF\nx\nEOF");
    assert_eq!(circling(601, vec![whole]), "—");
}

#[test]
fn files_are_the_newest_first_and_no_more_than_asked_for() {
    let read = |secs, file: &str| use_of("Read", secs, Some(file));
    let calls = vec![
        read(-59, "/w/1"),
        read(-58, "/w/2"),
        read(-57, "/w/3"),
        read(-56, "/w/1"),
        read(-55, "/w/4"),
        read(-54, "/w/5"),
    ];
    assert_eq!(names(&after(calls)), ["5", "4", "1", "3"]);
    let many = "cat a/1 a/2 a/3 a/4 a/5 a/6 a/7 a/8 a/9";
    let mut made = at_work();
    made.params.spans.files_now = 20;
    made.call("one", "c", run(-50, many), None);
    assert_eq!(row(&made).files.len(), 8);
}

/// What shipped is the newest thing that happened, and nothing before its
/// answer is there.
#[test]
fn a_session_says_the_newest_thing_it_shipped() {
    let mut made = at_work();
    let commit = run(-55, "git commit -qm a");
    made.call("one", "c1", commit, Some(done(-50)));
    made.call("one", "c2", run(-45, "git push -q"), None);
    let shipped = |made: &Made| row(made).shipped.map(|it| it.what);
    assert_eq!(shipped(&made).as_deref(), Some("commit"));
    let refused = run(-44, "git push -q");
    made.call("one", "c2", refused, Some(failed(-43, REFUSED)));
    assert_eq!(shipped(&made).as_deref(), Some("commit"));
    made.call("one", "c2", run(-45, "git push -q"), Some(done(-40)));
    assert_eq!(shipped(&made).as_deref(), Some("pushed"));
}

/// From `every_msgs_counts_a_reply_once`.
#[test]
fn a_reply_of_many_lines_is_one_message() {
    let mut made = Made::new();
    for secs in [-60, -59, -58] {
        made.reply("one", ("r1", secs), |_| {});
    }
    for secs in [-57, -57, -4_000] {
        made.say("one", secs, vec![Fact::Message(at(secs))]);
    }
    assert_eq!(row(&made).messages, "4");
    let hour = page_at(&made, 0, Range::Hour);
    assert_eq!(hour.now.rows[0].messages, "3");
}

#[test]
fn those_that_run_come_first_and_the_busiest_of_them() {
    let mut made = Made::new();
    for (session, replies, ends) in [
        ("a", 1, false),
        ("b", 3, false),
        ("c", 9, true),
        ("d", 1, false),
    ] {
        for n in 0..replies {
            let id = format!("{session}{n}");
            made.reply(session, (&id, -100 + n), |piece| piece.ends_turn = ends);
        }
    }
    let rows = rows(&made);
    let order: Vec<&str> = rows.iter().map(|row| row.session.as_str()).collect();
    assert_eq!(
        order,
        [
            "claude_code/b",
            "claude_code/a",
            "claude_code/d",
            "claude_code/c"
        ]
    );
}

/// The numbers are of the range; what a session is now is not.
#[test]
fn a_range_counts_from_its_first_second() {
    let mut made = Made::new();
    let written = |n| move |piece: &mut crate::facts::Piece| piece.tokens.written = n;
    made.reply("one", ("r1", -3_601), written(1));
    made.reply("one", ("r2", -3_600), written(20));
    made.reply("one", ("r3", -10), written(300));
    let of = |range| page_at(&made, 0, range).now.rows[0].written.whole.clone();
    assert!(of(Range::Hour).starts_with("320"), "{}", of(Range::Hour));
    assert!(of(Range::SixHours).starts_with("321"));
}

#[test]
fn a_row_opens_its_session_and_the_list_while_its_entity_is_not_known() {
    let mut made = at_work();
    let all = made.params.sessions_at.clone();
    assert_eq!(row(&made).opens, all);
    let (name, _) = made.facts.sessions().next().unwrap();
    let name = name.clone();
    made.facts.know(&name, crate::made::row());
    let id = crate::made::row();
    assert_eq!(row(&made).opens, format!("{all}&session={id}"));
}

#[test]
fn the_foot_of_the_menu_says_the_worst_there_is() {
    let mut made = Made::new();
    let stand = |made: &mut Made, both: [Option<Stands>; 2]| {
        for (adapter, stands) in made.params.adapters.clone().into_iter().zip(both) {
            let said = stands.ok_or_else(|| "no answer".to_string());
            let known = made.outside.adapters.entry(adapter.agent).or_default();
            known.take(said, at(-5), made.params.paces.adapters);
        }
        let page = page_at(made, 0, Range::Day);
        let light = |light: Light| (light.tone, light.said);
        (light(page.capture), light(page.adapters))
    };
    let behind = Stands::Behind {
        bytes: 5,
        since: at(-300),
        why: None,
    };
    let up = || Some(Stands::UpToDate);
    for (both, capture, adapters) in [
        (
            [up(), up()],
            (Tone::Good, "Capture up to date"),
            (Tone::Good, "2 of 2 adapters"),
        ),
        (
            [up(), Some(behind)],
            (Tone::Bad, "Capture behind"),
            (Tone::Good, "2 of 2 adapters"),
        ),
        (
            [None, Some(Stands::Stopped)],
            (Tone::Bad, "Capture stopped"),
            (Tone::Bad, "0 of 2 adapters"),
        ),
        (
            [up(), None],
            (Tone::NotKnown, "Capture not known"),
            (Tone::NotKnown, "1 of 2 adapters"),
        ),
    ] {
        let (is_capture, is_adapters) = stand(&mut made, both);
        assert_eq!((is_capture.0, is_capture.1.as_str()), capture);
        assert_eq!((is_adapters.0, is_adapters.1.as_str()), adapters);
    }
    let going = Going {
        failing: Some((at(-60), "refused".to_string())),
        ..Going::default()
    };
    let clock = (at(0), zone());
    let read = (&made.facts, &going);
    let page = status(clock, read, &made.outside, &made.params, Range::Day);
    assert_eq!(page.capture.tone, Tone::Bad);
    assert!(page
        .capture
        .hover
        .contains("gives no answer since 11:59 today"));
}
