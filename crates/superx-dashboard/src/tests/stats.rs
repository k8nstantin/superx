use super::*;
use crate::adapters::Stands;
use crate::did::{Did, Edit, Printed, Shell, Texts};
use crate::facts::{Asked, Done, Fact};
use crate::git::MainLine;
use crate::ground::grounds;
use crate::held::Going;
use crate::made::{asked, at, commit, done, on, Made, DAY};
use crate::marks::Mark;
use crate::range::Range;
use crate::today::Tone;

/// A command run in `/w/kite`.
fn run(secs: i64, command: &str) -> Asked {
    Asked {
        did: Did {
            shell: Some(Box::new(Shell::of(command, Some("/w/kite")))),
            ..Did::default()
        },
        ..asked("r1", secs, command)
    }
}

/// A change of `file` that puts the text `put` in and takes `out` out.
fn edit(file: &str, secs: i64, (out, put): (Option<u64>, Option<u64>)) -> Asked {
    Asked {
        tool: "Edit".into(),
        command: None,
        file: Some(file.into()),
        did: Did {
            texts: Texts { put, out },
            edit: Some(Edit {
                added: 3,
                replaced: Some(1),
            }),
            shell: None,
        },
        ..asked("r1", secs, "")
    }
}

/// The answer of a gate that passed.
fn passed(secs: i64, gate: &str) -> Done {
    let mut done = done(secs);
    done.heard.gates = vec![gate.into()];
    done
}

/// One session at work in the product `kite`, its one reply two hours ago.
fn at_work() -> Made {
    let mut made = Made::new();
    made.products(&["kite", "string"]);
    made.reply("one", ("r1", -7200), on("kite", "7-tail"));
    made
}

/// The section of the last day at noon.
fn stats_of(made: &Made, going: &Going) -> Stats {
    let work = made.work(0);
    let grounds = grounds(&work);
    let tasks = crate::tasks::tasks(&work, &grounds);
    let days = crate::days::Days::of(&work, &grounds);
    let page = Page {
        work: &work,
        grounds: &grounds,
        tasks: &tasks,
        going,
        days: &days,
    };
    stats(&page, &made.facts.rows, Range::Day)
}

fn day(made: &Made) -> Stats {
    stats_of(made, &Going::default())
}

/// The session `at_work` after these calls.
fn after(calls: Vec<(Asked, Done)>) -> Stats {
    let mut made = at_work();
    for (n, (call, result)) in calls.into_iter().enumerate() {
        made.call("one", &format!("c{n}"), call, Some(result));
    }
    day(&made)
}

const OPEN: &str = "gh pr create --fill";

fn opened(secs: i64) -> Done {
    Done {
        printed: Printed::of("https://github.com/ann/kite/pull/9"),
        ..done(secs)
    }
}

#[test]
fn a_rate_is_whole_tokens_for_each_thing_and_none_of_nothing() {
    let made = Made::new();
    let work = made.work(0);
    let both = Both {
        n: 7,
        one: None,
        without: 0,
    };
    assert_eq!(each(&work, both, 0), None);
    let rate = each(&work, both, 2).unwrap();
    assert_eq!((rate.n, rate.one), (3.5, None));
    assert_eq!(work.now, at(0));
}

#[test]
fn a_pull_request_is_gated_when_every_gate_passed_since_the_last_change() {
    let change = |secs| (edit("/w/kite/a.rs", secs, (None, None)), done(secs));
    let gates = |from: i64| {
        vec![
            (run(from, "cargo test"), passed(from, "test")),
            (run(from + 1, "cargo clippy"), passed(from + 1, "lint")),
            (
                run(from + 2, "python3 skill_audit.py"),
                passed(from + 2, "audit"),
            ),
        ]
    };
    let open = || (run(-100, OPEN), opened(-99));
    let counts = |calls| {
        let of = after(calls).deviations;
        (of.gated.0, of.ungated.0)
    };
    let mut all = vec![change(-900)];
    all.extend(gates(-800));
    all.push(open());
    assert_eq!(counts(all.clone()), (1, 0));
    all.insert(4, change(-500));
    assert_eq!(counts(all), (0, 1), "a change after the gates");
    assert_eq!(counts(vec![change(-900), open()]), (0, 1));
    assert_eq!(counts(vec![open()]), (0, 0), "nothing was changed");
}

#[test]
fn a_text_put_into_two_files_is_a_copy_and_one_put_back_is_undone() {
    let of = after(vec![
        (edit("/w/kite/a.rs", -900, (None, Some(5))), done(-900)),
        (edit("/w/kite/b.rs", -800, (None, Some(5))), done(-800)),
        (edit("/w/kite/a.rs", -700, (Some(5), Some(6))), done(-700)),
        (edit("/w/kite/a.rs", -600, (Some(6), Some(5))), done(-600)),
    ]);
    assert_eq!(of.deviations.copies, [["/w/kite/a.rs", "/w/kite/b.rs"]]);
    assert_eq!(of.totals.all.undone.0, 1);
    // The text 5 stood from its newest writing on, and 6 a hundred seconds.
    assert_eq!(of.quality.lived_secs, Some(100.0));
}

#[test]
fn a_file_first_written_whole_by_a_command_is_new_and_one_met_before_is_not() {
    let write = |file: &str| format!("cat > /w/kite/{file} <<'E'\none\ntwo\nE");
    let of = after(vec![
        (run(-900, &write("new.md")), done(-900)),
        (run(-800, "cat /w/kite/old.md"), done(-800)),
        (run(-700, &write("old.md")), done(-700)),
        (run(-600, &write("new.md")), done(-600)),
    ]);
    let all = of.totals.all;
    assert_eq!((all.files.0, all.new_files.0), (2, 1));
}

#[test]
fn a_read_in_another_repository_is_outside_and_its_file_is_named() {
    let read = |secs, file: &str| Asked {
        tool: "Read".into(),
        command: None,
        file: Some(file.into()),
        ..asked("r1", secs, "")
    };
    let of = after(vec![
        (read(-900, "/w/kite/a.rs"), done(-900)),
        (read(-800, "/w/string/b.rs"), done(-800)),
        (read(-700, "/tmp/c.txt"), done(-700)),
    ]);
    assert_eq!(of.exposure.outside.0, 1);
    assert_eq!(of.exposure.outside_files, ["/w/string/b.rs"]);
    let lamp = of.lamps.iter().find(|lamp| lamp.name == "Outside reads");
    let lamp = lamp.unwrap();
    assert_eq!((lamp.word.as_str(), lamp.tone), ("1", Tone::Look));
    assert_eq!(lamp.hover, "/w/string/b.rs");
}

#[test]
fn how_soon_work_is_checked_runs_from_the_first_change_to_the_next_test() {
    let of = after(vec![
        (edit("/w/kite/a.rs", -900, (None, None)), done(-900)),
        (edit("/w/kite/a.rs", -880, (None, None)), done(-880)),
        (run(-840, "cargo test"), done(-830)),
        (run(-700, "cargo test"), done(-690)),
    ]);
    assert_eq!(of.quality.checked_secs, Some(60.0));
    assert_eq!(of.totals.all.test_runs.0, 2);
}

#[test]
fn a_refused_call_is_a_denial_and_no_failure() {
    let refused = Done {
        error: Some("The user doesn't want to proceed with this tool use.".into()),
        ..done(-900)
    };
    let failed = Done {
        error: Some("no such file".into()),
        ..done(-800)
    };
    let of = after(vec![
        (run(-900, "git status"), refused),
        (run(-800, "ls"), failed),
        (run(-700, "ls"), done(-700)),
    ]);
    assert_eq!((of.totals.denials.0, of.totals.all.fails.0), (1, 1));
    assert_eq!(of.totals.fail_share, Some(0.5));
    assert_eq!(of.totals.git.0, 0, "it did not run");
    let [bash] = of.quality.tools.as_slice() else {
        panic!("one tool: {:?}", of.quality.tools)
    };
    let counts = (bash.answered.0, bash.failed.0, bash.refused.0);
    assert_eq!(counts, (1, 1, 1));
}

#[test]
fn a_range_is_parted_by_the_hour_with_the_empty_ones_and_a_long_one_by_the_day() {
    let made = at_work();
    let work = made.work(0);
    let slots_from = |secs| slots::slots(&Span::of(&work, at(secs)));
    let hours = slots_from(-3 * 3600);
    let names: Vec<&str> = hours.iter().map(|slot| slot.name.as_str()).collect();
    assert_eq!(names, ["09:00", "10:00", "11:00", "12:00"]);
    let wrote: Vec<u64> = hours.iter().map(|slot| slot.sessions.0).collect();
    assert_eq!(wrote, [0, 1, 0, 0]);
    let days = slots_from(-4 * DAY);
    assert_eq!(days.len(), 5);
    assert_eq!(days[4].sessions.0, 1);
}

#[test]
fn a_landing_with_more_lines_than_the_bound_is_drawn_apart_and_counts_nowhere() {
    let mut made = at_work();
    let commits = vec![
        commit(("c2", "t2"), -3_000, "many", 100_001),
        commit(("c1", "t1"), -6_000, "few", 40),
    ];
    made.main_line("kite", MainLine::made(commits));
    let of = day(&made);
    assert_eq!(of.totals.landed.0, 40);
    let [.., week] = of.worth.each.as_slice() else {
        panic!("four weeks")
    };
    assert_eq!((week.name.as_str(), week.kept), ("this week", 40));
    let apart: Vec<i64> = week.apart.iter().map(|apart| apart.lines).collect();
    assert_eq!(apart, [100_001]);
    assert_eq!(week.rate.n, None, "too few tokens to say");
}

#[test]
fn as_many_weeks_and_minutes_are_drawn_as_the_parameter_says() {
    let mut made = at_work();
    let drawn = |made: &Made| {
        let of = day(made);
        (of.worth.each.len(), of.history.minutes.len())
    };
    assert_eq!(drawn(&made), (4, 60));
    (made.params.lists.weeks, made.params.lists.minutes) = (2, 5);
    assert_eq!(drawn(&made), (2, 5));
}

#[test]
fn every_row_of_the_window_is_in_its_day_and_in_its_hour_of_the_week() {
    let mut made = at_work();
    for secs in [-3_600, -3_500, -DAY] {
        made.facts.rows.add(at(secs), "message");
    }
    let of = day(&made).history;
    let days: Vec<u64> = of.days.iter().rev().map(|day| day.rows.0).collect();
    assert_eq!(days[..3], [2, 1, 0], "today, yesterday, the day before");
    assert_eq!((of.week.len(), of.week[0].len()), (7, 24));
    let (saturday, friday) = (&of.week[6], &of.week[5]);
    assert_eq!((saturday[11].0, friday[12].0), (2, 1));
    let all: u64 = of.week.iter().flatten().map(|hour| hour.0).sum();
    assert_eq!(all, 3);
}

#[test]
fn a_program_is_up_down_or_not_known_and_the_lamp_says_the_worst() {
    let mut made = at_work();
    let at_a_port = serde_json::json!({ "name": "Another", "does": "Listens", "port": 5150, "known_by": "port" });
    let at_a_port = serde_json::from_value(at_a_port).unwrap();
    made.params.programs.push(at_a_port);
    let runs = |of: &Stats| -> Vec<Option<bool>> {
        of.systems.programs.iter().map(|one| one.runs).collect()
    };
    let lamp = |of: &Stats| {
        let lamp = of.lamps.iter().find(|lamp| lamp.name == "Programs");
        lamp.map(|lamp| (lamp.tone, lamp.word.clone(), lamp.hover.clone()))
            .unwrap()
    };
    let nothing_asked = day(&made);
    let unsure = [Some(true), None, None, Some(true), None];
    assert_eq!(runs(&nothing_asked), unsure);
    assert_eq!(lamp(&nothing_asked).0, Tone::NotKnown);
    let pace = made.params.paces.adapters;
    for (agent, stands) in [
        ("claude_code", Stands::UpToDate),
        ("antigravity", Stands::Stopped),
    ] {
        let known = made.outside.adapters.entry(agent.into()).or_default();
        known.take(Ok(stands), at(0), pace);
    }
    made.outside.ports.insert(5150, true);
    let one_down = day(&made);
    let is = [Some(true), Some(true), Some(false), Some(true), Some(true)];
    assert_eq!(runs(&one_down), is);
    let (tone, word, hover) = lamp(&one_down);
    assert_eq!((tone, word.as_str()), (Tone::Bad, "1 is down"));
    assert_eq!(hover, "Antigravity adapter");
    let failing = Going {
        failing: Some((at(0), "no answer".into())),
        ..Going::default()
    };
    assert_eq!(runs(&stats_of(&made, &failing))[0], Some(false));
}

#[test]
fn what_happened_beside_the_calls_is_counted_by_its_kind() {
    let mut made = at_work();
    let waited = |millis| Mark::Waited {
        what: "turn_duration".into(),
        millis,
    };
    let marks = [
        Mark::SteppedIn,
        Mark::Emptied(Some(900)),
        Mark::Emptied(Some(700)),
        waited(2_000),
        waited(9_000),
    ];
    for (n, mark) in (0..).zip(marks) {
        let when = -600 + n;
        made.say("one", when, vec![Fact::Mark(at(when), mark)]);
    }
    let of = day(&made);
    assert_eq!((of.totals.stepped_in.0, of.totals.emptied.0), (1, 2));
    let [emptied] = of.quality.emptied.as_slice() else {
        panic!("one session: {:?}", of.quality.emptied)
    };
    assert_eq!(emptied.largest.as_ref().map(|most| most.n), Some(900.0));
    let [wait] = of.quality.waits.as_slice() else {
        panic!("one wait: {:?}", of.quality.waits)
    };
    assert_eq!((wait.times.0, wait.all.as_str()), (2, "11 s"));
    assert_eq!(wait.longest, "9 s");
}

#[test]
fn an_empty_window_is_nothing_and_no_fault() {
    let of = day(&Made::new());
    assert_eq!((of.totals.calls.0, of.totals.fail_share), (0, None));
    assert_eq!(of.totals.a_landed_line, None);
    assert!(of.comparison.models.is_empty() && of.fleet.minds.is_empty());
}
