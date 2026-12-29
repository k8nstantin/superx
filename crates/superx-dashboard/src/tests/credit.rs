use super::*;
use std::collections::HashMap;

use crate::git::{Commit, MainLine};
use crate::ground::grounds;
use crate::made::{at, commit, on, Made};
use crate::standing::{Basis, Standing};
use crate::stats::comparison::comparison;

/// A reply of `model` on a branch of `kite` that wrote `written` tokens.
fn wrote(made: &mut Made, (id, secs): (&str, i64), (model, branch): (&str, &str), written: u64) {
    made.reply("one", (id, secs), |piece| {
        on("kite", branch)(piece);
        piece.model = Some(model.into());
        piece.tokens.written = written;
    });
}

/// The main line of `kite`, and of each of its commits the lines that landed
/// and those still there.
fn lands(made: &mut Made, commits: Vec<Commit>, stood: &[(&str, u64, u64)]) {
    let line = MainLine::made(commits);
    let landings = stood.iter().map(|(id, landed, kept)| {
        let stood = Stood {
            landed: *landed,
            kept: *kept,
        };
        ((*id).to_string(), stood)
    });
    let standing = Standing {
        basis: Basis {
            tip: line.tip.clone(),
            from: line.from,
            own_names: Vec::new(),
            comparing: made.params.comparing,
            not_code: Vec::new(),
        },
        landings: landings.collect::<HashMap<_, _>>(),
        files: 1,
        left_out: 2,
    };
    made.main_line("kite", line);
    let known = made.outside.standings.entry("/w/kite/.git".into());
    let pace = made.params.paces.git;
    known.or_default().take(Ok(standing), at(0), pace);
}

fn kite() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    made
}

fn id(model: &str) -> Id {
    Some(model.into())
}

const HOUR: i64 = 3_600;

#[test]
fn a_landing_is_of_the_models_of_its_task_by_their_share_of_the_tokens() {
    let mut made = kite();
    wrote(&mut made, ("r1", -9 * HOUR), ("opus", "7-tail"), 300);
    wrote(&mut made, ("r2", -8 * HOUR), ("fable", "7-tail"), 100);
    wrote(&mut made, ("r3", -8 * HOUR + 1), ("fable", "8-nose"), 50);
    let merge = "Merge pull request #9 from ann/7-tail";
    let commits = vec![commit(("c1", "t1"), -7 * HOUR, merge, 80)];
    lands(&mut made, commits, &[("c1", 80, 20)]);
    let work = made.work(0);
    let of = credits(&work, &grounds(&work));
    let (opus, fable) = (of.models[&id("opus")], of.models[&id("fable")]);
    assert_eq!((opus.lines.landed, opus.lines.kept), (60.0, 15.0));
    assert_eq!((fable.lines.landed, fable.lines.kept), (20.0, 5.0));
    assert_eq!((opus.landed_tokens, opus.kept_tokens), (300, 75.0));
    // The other task is written to since three days ago: still in work.
    assert_eq!((fable.landed_tokens, fable.in_work), (100, 50));
    assert_eq!(of.left_out, 2);
}

#[test]
fn a_model_is_compared_by_the_turns_that_went_into_landings() {
    let mut made = kite();
    for n in 0..20 {
        made.turn("one", -9 * HOUR + n * 10, "go on");
        let reply = format!("r{n}");
        wrote(
            &mut made,
            (&reply, -9 * HOUR + n * 10 + 1),
            ("opus", "7-tail"),
            10,
        );
    }
    let merge = "Merge pull request #9 from ann/7-tail";
    let commits = vec![commit(("c1", "t1"), -7 * HOUR, merge, 200)];
    lands(&mut made, commits.clone(), &[("c1", 200, 150)]);
    let is_enough = |made: &Made| {
        let work = made.work(0);
        comparison(&work, &grounds(&work)).models[0].is_enough
    };
    assert!(is_enough(&made));
    lands(&mut made, commits.clone(), &[("c1", 200, 99)]);
    assert!(!is_enough(&made), "one line too few is still there");
    lands(&mut made, commits, &[]);
    assert!(!is_enough(&made), "its turns went into no landing");
}

#[test]
fn a_landing_without_a_task_is_of_what_was_written_since_the_one_before() {
    let mut made = kite();
    wrote(&mut made, ("r1", -9 * HOUR), ("opus", "main"), 10);
    wrote(&mut made, ("r2", -7 * HOUR), ("fable", "main"), 10);
    wrote(&mut made, ("r3", -5 * HOUR), ("haiku", "main"), 10);
    let commits = vec![
        commit(("c2", "t2"), -6 * HOUR, "second", 5),
        commit(("c1", "t1"), -8 * HOUR, "first", 7),
    ];
    lands(&mut made, commits, &[("c1", 7, 7), ("c2", 5, 0)]);
    let work = made.work(0);
    let of = credits(&work, &grounds(&work));
    let landed = |model| of.models[&id(model)].lines.landed;
    assert_eq!((landed("opus"), landed("fable")), (7.0, 5.0));
    let last = of.models[&id("haiku")];
    assert_eq!((last.landed_tokens, last.in_work), (0, 10));
}

#[test]
fn a_product_whose_landings_are_not_read_yet_counts_nowhere_and_is_named() {
    let mut made = kite();
    wrote(&mut made, ("r1", -HOUR), ("opus", "7-tail"), 300);
    let line = MainLine::made(vec![commit(("c1", "t1"), -HOUR, "first", 7)]);
    made.main_line("kite", line);
    let work = made.work(0);
    let of = credits(&work, &grounds(&work));
    assert!(of.models.is_empty());
    assert_eq!(of.not_judged, ["kite".into()]);
    let shown = comparison(&work, &grounds(&work));
    assert_eq!(shown.not_judged, ["kite"]);
}

#[test]
fn work_in_no_repository_never_landed() {
    let mut made = Made::new();
    made.reply("one", ("r1", -HOUR), |piece| {
        piece.tokens.written = 40;
    });
    let work = made.work(0);
    let shown = comparison(&work, &grounds(&work));
    let [one] = shown.models.as_slice() else {
        panic!("one model: {:?}", shown.models)
    };
    assert_eq!((one.never_landed.0, one.in_work.0), (40, 0));
    assert!(!one.is_enough);
    // No line of its agent ever said that the operator broke in.
    assert_eq!(one.stepped_in, None);
}

#[test]
fn a_switch_of_the_model_is_counted_with_the_lines_of_the_time_after_it() {
    use crate::did::{Did, Edit};
    use crate::facts::Asked;
    use crate::made::{asked, done};
    let mut made = kite();
    wrote(&mut made, ("r1", -9 * HOUR), ("opus", "7-tail"), 10);
    wrote(&mut made, ("r2", -8 * HOUR), ("fable", "7-tail"), 10);
    wrote(&mut made, ("r3", -8 * HOUR + 5), ("fable", "7-tail"), 10);
    let soon_and_late = [(-8 * HOUR + 60, 6, 2), (-5 * HOUR, 100, 100)];
    for (secs, added, replaced) in soon_and_late {
        let edit = Asked {
            tool: "Edit".into(),
            command: None,
            file: Some("/w/kite/a.rs".into()),
            did: Did {
                edit: Some(Edit {
                    added,
                    replaced: Some(replaced),
                }),
                ..Did::default()
            },
            ..asked("r3", secs, "")
        };
        made.call("one", &format!("c{secs}"), edit, Some(done(secs + 1)));
    }
    let work = made.work(0);
    let shown = comparison(&work, &grounds(&work));
    let [switch] = shown.switches.as_slice() else {
        panic!("one switch: {:?}", shown.switches)
    };
    let counts = (switch.times.0, switch.added.0, switch.removed.0);
    assert_eq!(counts, (1, 6, 2));
    assert_eq!(shown.after_switch, "first hour");
}
