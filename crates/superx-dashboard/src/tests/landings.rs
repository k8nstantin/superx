use std::collections::HashMap;

use super::*;
use crate::hub::{Checks, Pull};

fn at(place: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_798_286_400 + place * 60, 0).unwrap()
}

/// Commits of these trees and texts, the oldest first, each ten lines more and
/// one less.
fn line(commits: &[(&str, &str, &str)]) -> MainLine {
    let commit = |(place, (tree, subject, body)): (usize, &(&str, &str, &str))| Commit {
        id: format!("{place:x}abc"),
        tree: (*tree).into(),
        parents: vec!["p".into()],
        files: Vec::new(),
        author: if subject.starts_with("other") {
            "Bo"
        } else {
            "Ann"
        }
        .into(),
        at: at(i64::try_from(place).unwrap()),
        subject: (*subject).into(),
        body: (*body).into(),
        added: 10,
        removed: 1,
    };
    let mut commits: Vec<Commit> = commits.iter().enumerate().map(commit).collect();
    commits.reverse();
    MainLine::made(commits)
}

fn read(line: &MainLine, hub: Option<&Hub>) -> Vec<Landing> {
    let patterns = crate::params::resolve(&HashMap::new())
        .unwrap()
        .params
        .task_patterns;
    let known = Known {
        own_names: &["Ann"],
        hub,
        patterns: &patterns,
        is_task: &|task| ["7", "ABC-8"].contains(&task),
    };
    landings(line, &known)
}

/// For each landing: the place of the one that took it out, whether it only
/// took out another, and its lines that stayed.
fn out(commits: &[(&str, &str, &str)]) -> Vec<(Option<i64>, bool, i64)> {
    let place = |out: DateTime<Utc>| (out - at(0)).num_minutes();
    let read = read(&line(commits), None);
    read.iter()
        .map(|l| (l.taken_out.map(place), l.takes_out, l.stayed()))
        .collect()
}

#[test]
fn a_landing_with_an_earlier_tree_took_out_everything_between() {
    let commits = [
        ("a", "one", ""),
        ("b", "two", ""),
        ("c", "three", ""),
        ("a", "back", ""),
        ("d", "four", ""),
    ];
    let expected = [
        (None, false, 9),
        (Some(3), false, 0),
        (Some(3), false, 0),
        (None, true, 0),
        (None, false, 9),
    ];
    assert_eq!(out(&commits), expected);
    let empty = [("a", "one", ""), ("a", "nothing in it", "")];
    assert_eq!(out(&empty), [(None, false, 9), (None, false, 9)]);
}

#[test]
fn a_landing_that_says_it_reverts_another_took_it_out() {
    let commits = [
        ("a", "one", ""),
        ("b", "two", ""),
        ("c", "Revert", "This reverts commit 0abc.\n"),
    ];
    assert_eq!(
        out(&commits),
        [(Some(2), false, 0), (None, false, 9), (None, true, 0)]
    );
    let older = [
        ("a", "one", ""),
        ("b", "Revert", "This reverts commit fffff."),
    ];
    assert_eq!(
        out(&older),
        [(None, false, 9), (None, true, 0)],
        "one before the window"
    );
}

#[test]
fn what_is_taken_out_and_brought_back_is_there() {
    let commits = [
        ("a", "one", ""),
        ("b", "two", ""),
        ("a", "out", ""),
        ("b", "in again", ""),
    ];
    let expected = [
        (None, false, 9),
        (None, false, 9),
        (Some(3), true, 0),
        (None, true, 0),
    ];
    assert_eq!(out(&commits), expected);
}

#[test]
fn a_landing_is_of_the_task_its_pull_request_its_branch_or_its_first_line_names() {
    let subjects = [
        "anything",
        "Merge pull request #3 from ann/feat/7-tail",
        "Merged in ABC-8-tail (pull request #4)",
        "kite: a tail (#7) (#9)",
        "ABC-8: a tail",
        "other: no task of ours (#12)",
        "Merge pull request #5 from ann/main",
    ];
    let commits: Vec<_> = subjects
        .iter()
        .map(|subject| (*subject, *subject, ""))
        .collect();
    let line = line(&commits);
    let hub = Hub {
        pulls: vec![Pull {
            number: 3,
            title: String::new(),
            branch: "feat/42-string".into(),
            opened: at(0),
            is: Became::Merged {
                at: at(0),
                commit: Some("0abc".into()),
            },
            lines: (0, 0),
            checks: Checks::default(),
        }],
        ..Hub::default()
    };
    let read = read(&line, Some(&hub));
    let tasks: Vec<_> = read.iter().map(|landing| landing.task.as_deref()).collect();
    assert_eq!(
        tasks,
        [
            Some("42"),
            Some("7"),
            Some("ABC-8"),
            Some("7"),
            Some("ABC-8"),
            None,
            None
        ]
    );
    let own: Vec<_> = read.iter().map(|landing| landing.is_own).collect();
    assert_eq!(own, [true, true, true, true, true, false, true]);
}
