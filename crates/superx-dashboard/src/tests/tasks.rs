use super::*;
use crate::facts::Asked;
use crate::git::{Commit, MainLine};
use crate::ground::grounds;
use crate::hub::{Checks, Hub, Issue};
use crate::made::{asked, at, done, on, Made};

fn pull(number: u64, branch: &str, is: Became, checks: Checks) -> Pull {
    Pull {
        number,
        title: format!("pull {number}"),
        branch: branch.into(),
        opened: at(-100),
        is,
        lines: (5, 1),
        checks,
    }
}

const OPEN: Became = Became::Open {
    is_draft: false,
    conflicts: false,
};

fn passed(passed: u64, failed: u64) -> Checks {
    Checks {
        passed,
        failed,
        running: 0,
    }
}

fn of<T>(made: &Made, key: &str, look: impl Fn(&Task<'_, '_>) -> T) -> T {
    let work = made.work(0);
    let grounds = grounds(&work);
    let tasks = tasks(&work, &grounds);
    look(tasks.iter().find(|task| *task.key == *key).unwrap())
}

/// One of thirty lines more and four less.
fn commit(id: &str, secs: i64, subject: &str) -> Commit {
    Commit {
        id: id.into(),
        tree: id.into(),
        parents: vec!["p".into()],
        files: Vec::new(),
        author: "Ann".into(),
        at: at(secs),
        subject: subject.into(),
        body: String::new(),
        added: 30,
        removed: 4,
    }
}

/// Three replies of two sessions, two on the task 7, and what landed.
fn tail() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -500), on("kite", "feat/7-long-tail"));
    made.reply("two", ("r2", -400), on("kite", "fix/7_short"));
    made.reply("two", ("r3", -10), on("kite", "main"));
    let commits = vec![
        commit("c2", -50, "x (#9)"),
        commit("c1", -300, "kite: a tail (#7) (#8)"),
    ];
    made.main_line("kite", MainLine::made(commits));
    made
}

#[test]
fn a_task_has_its_replies_landings_and_pull_requests() {
    let mut made = tail();
    let look = |task: &Task<'_, '_>| {
        (
            task.title.clone().unwrap(),
            task.replies.len(),
            task.stayed(),
            task.stage(),
        )
    };
    assert_eq!(
        of(&made, "7", look),
        ("short".into(), 2, 26, Stage::Finished)
    );
    let hub = Hub {
        pulls: vec![
            pull(8, "feat/7-long-tail", OPEN, passed(1, 0)),
            pull(9, "a-string", OPEN, passed(0, 0)),
            pull(2, "old", Became::Closed { at: None }, passed(0, 0)),
        ],
        issues: vec![Issue {
            number: 7,
            title: "A tail".into(),
        }],
        is_part: false,
    };
    made.hub("kite", hub);
    assert_eq!(
        of(&made, "7", look),
        ("A tail".into(), 2, 26, Stage::WaitingForYou),
        "the session went on to main"
    );
    assert_eq!(
        of(&made, "a-string", look),
        ("pull 9".into(), 0, 0, Stage::WaitingForYou)
    );
    let work = made.work(0);
    let ground = grounds(&work);
    assert_eq!(
        tasks(&work, &ground).len(),
        2,
        "a closed one nobody worked on is none"
    );
    made.reply("one", ("r4", -9), on("kite", "feat/7-long-tail"));
    assert_eq!(of(&made, "7", |task| task.stage()), Stage::InReview);
}

#[test]
fn a_task_is_checked_by_its_newest_pull_request_or_the_tests_that_ran_last() {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -500), on("kite", "7-tail"));
    let checked = |made: &Made| {
        let params = made.params.clone();
        of(made, "7", |task| task.checked(&params))
    };
    assert_eq!(checked(&made), Checked::Not);
    let ran = |passed, failed| Tests { passed, failed };
    let mut result = |id: &str, secs, command: &str, cargo, pytest| {
        let mut done = done(secs);
        (done.cargo, done.pytest) = (cargo, pytest);
        made.call("one", id, asked("r1", secs, command), Some(done));
    };
    result("c1", -400, "cargo test", Some(ran(3, 0)), None);
    result("c2", -300, "pytest -q", None, Some(ran(5, 2)));
    result("c3", -200, "cat old.log", Some(ran(9, 9)), None);
    result("c4", -100, "cargo test", None, Some(ran(1, 1)));
    result("c5", -50, "cargo test", Some(ran(0, 0)), None);
    assert_eq!(checked(&made), Checked::Tests(ran(5, 2), at(-300)));
    let hub = |checks| Hub {
        pulls: vec![
            pull(3, "7-tail", OPEN, passed(9, 0)),
            pull(4, "7-tail", OPEN, checks),
        ],
        ..Hub::default()
    };
    made.hub("kite", hub(passed(6, 1)));
    assert_eq!(checked(&made), Checked::Checks(passed(6, 1)));
    made.hub("kite", hub(passed(0, 0)));
    assert_eq!(
        checked(&made),
        Checked::Tests(ran(5, 2), at(-300)),
        "it has no checks"
    );
}

#[test]
fn what_an_agent_does_is_told_by_what_it_edits_and_runs() {
    let does = |files: &[&str], commands: &[&str]| {
        let mut made = Made::new();
        made.reply("one", ("r1", 0), |_| {});
        for (n, file) in files.iter().enumerate() {
            let edit = Asked {
                act: Act::Edit,
                file: Some((*file).into()),
                command: None,
                ..asked("r1", 0, "")
            };
            made.call("one", &format!("e{n}"), edit, None);
        }
        for (n, command) in commands.iter().enumerate() {
            made.call("one", &format!("c{n}"), asked("r1", 0, command), None);
        }
        let work = made.work(1);
        let replies: Vec<_> = work.replies.iter().collect();
        what_it_does(&replies, &made.params)
    };
    assert_eq!(does(&[], &["ls"]), "Reads and runs commands");
    assert_eq!(does(&["a.rs"], &[]), "Writes code");
    assert_eq!(
        does(&["a.md"], &["cargo test"]),
        "Writes documents and runs tests"
    );
    assert_eq!(does(&[], &["cargo test"]), "Runs tests");
    assert_eq!(
        does(&["a.rs", "b.xml"], &["cargo test"]),
        "Writes code, writes documents and runs tests"
    );
    assert_eq!(
        does(&["a.rs", "b.rs", "c", "d.py", "e.rs", "f.md"], &[]),
        "Writes code",
        "under a fifth"
    );
}

#[test]
fn what_is_not_known_of_a_product_is_said_with_why() {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -500), on("kite", "7-tail"));
    let said = |made: &Made| {
        let work = made.work(0);
        let ground = grounds(&work).remove(0);
        (
            ground.landings.is_some(),
            ground.hub.is_some(),
            ground.not_known,
        )
    };
    assert_eq!(
        said(&made),
        (
            false,
            false,
            vec![
                "Its pull requests are not read yet.".to_string(),
                "Its main line is not read yet.".to_string()
            ]
        )
    );
    made.main_line("kite", MainLine::made(Vec::new()));
    made.hub("kite", Hub::default());
    assert_eq!(said(&made), (true, true, Vec::new()));
    made.fail("kite", -60, "no answer in 30 s");
    assert_eq!(
        said(&made),
        (
            true,
            true,
            vec![
                "GitHub is not known since 11:59 today: no answer in 30 s.".to_string(),
                "Its main line is not known since 11:59 today: no answer in 30 s.".to_string()
            ]
        ),
        "what it said before is still there"
    );
}

#[test]
fn a_clone_that_does_not_answer_hides_nothing_while_another_one_does() {
    let mut made = Made::new();
    made.products(&["kite", "kite-old"]);
    let same = [("kite-old".to_string(), "kite".to_string())];
    made.params.products = same.into_iter().collect();
    made.reply("one", ("r1", -500), on("kite", "7-tail"));
    made.main_line("kite", MainLine::made(Vec::new()));
    made.hub("kite", Hub::default());
    made.hub("kite-old", Hub::default());
    let not_known = |made: &Made| grounds(&made.work(0)).remove(0).not_known;
    made.fail("kite-old", -60, "it has no main line");
    let of_git = |all: Vec<String>| all.into_iter().any(|one| one.starts_with("Its main line"));
    assert!(!of_git(not_known(&made)), "the other clone answers");
    made.fail("kite", -60, "no answer in 30 s");
    assert!(of_git(not_known(&made)), "the one it is read from does not");
}
