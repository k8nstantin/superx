//! Which files are captured and whose: a session's transcripts, its side files
//! and those of no session, on made-up projects in a scratch root.

use std::sync::Arc;

use super::common::gate::Act;
use super::common::looks::Looks;
use super::common::rig::{of, pass_at, version_of, Rig};
use super::common::{self, *};
use superx_claude_code::names::{OFFSET_TYPE, VERSION_TYPE};
use superx_claude_code::params::{FILE_BYTES_PARAM, FOLDER_DEPTH_PARAM, PASS_BYTES_PARAM};
use superx_claude_code::rows::{Reaches, CAPTURE_ERROR, TRANSCRIPT_EVENT};
use superx_claude_code::tree::{key, Owner};
use superx_jeffe::{Call, Table};

fn len(s: &str) -> u64 {
    u64::try_from(s.len()).expect("small")
}

fn side(session: Option<&str>, path: &str, text: &str) -> (Option<String>, String, Option<String>) {
    let text = Some(text.to_string());
    (session.map(str::to_string), path.to_string(), text)
}

/// Three transcripts of one session, each grown in one pass: after each batch
/// the position names all three, each at what is written. One that is gone
/// stays in it, and is not read again when it is back.
#[tokio::test]
async fn a_sessions_position_names_each_of_its_transcripts_at_what_is_written() {
    let rig = Rig::on_the_engine().await;
    let paths = [
        rig.root.transcript(S1),
        rig.root.subagent(S1, "agent-1"),
        rig.root.subagent(S1, "workflows/w/agent-2"),
    ];
    for (path, n) in paths.iter().zip([2, 3, 4]) {
        put(path, steps(n * 10, n).as_bytes());
    }
    let mut capture = rig.begin().await;
    assert_eq!(pass_at(&mut capture, 0).await.batches, 3);
    for (path, n) in paths.iter().zip([2, 3, 4]) {
        append(path, steps(n * 10 + n, 1).as_bytes());
    }
    assert_eq!(pass_at(&mut capture, 5).await.batches, 3);
    let positions = rig.positions(&of(S1), &OFFSET_TYPE).await;
    let ends: Vec<Reaches> = positions
        .iter()
        .map(|p| superx_claude_code::rows::reaches_of(Some(p)).expect("its shape"))
        .collect();
    let of_each = |reaches: &Reaches| {
        let of = |path: &std::path::PathBuf| reaches.get(&key(path)).map(|to| to.lines);
        paths.each_ref().map(of)
    };
    let lines: Vec<_> = ends.iter().map(of_each).collect();
    let wanted = [
        [Some(2), None, None],
        [Some(2), Some(3), None],
        [Some(2), Some(3), Some(4)],
        [Some(3), Some(3), Some(4)],
        [Some(3), Some(4), Some(4)],
        [Some(3), Some(4), Some(5)],
    ];
    assert_eq!(lines, wanted);
    let last = positions[5].last_processed.as_deref();
    assert_eq!(last, Some(&*steps(40, 5).len().to_string()));

    let kept = steps(30, 4);
    std::fs::remove_file(&paths[1]).expect("gone");
    append(&paths[0], steps(23, 1).as_bytes());
    assert_eq!(pass_at(&mut capture, 10).await.lines, 1);
    put(&paths[1], kept.as_bytes());
    assert!(!pass_at(&mut capture, 15).await.wrote(), "back, as it was");
    assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
}

/// A session that has files in two projects is one session with both.
#[tokio::test]
async fn a_session_in_two_projects_is_one_session_with_the_files_of_both() {
    let rig = Rig::on_the_engine().await;
    rig.root.write(S1, steps(0, 2).as_bytes());
    let other = rig.root.0.join("q").join(format!("{S1}.jsonl"));
    put(&other, steps(2, 3).as_bytes());
    assert_eq!(pass_at(&mut rig.begin().await, 0).await.lines, 5);
    assert_eq!(rig.texts(S1).await, lines_of(&steps(0, 5)));
    assert_eq!(rig.position(S1).await.len(), 2);
}

/// Each side file is there once as its session's, or as the agent's when it is
/// of no session; one seen before its session's transcript is that session's
/// too, and is there once.
#[tokio::test]
async fn a_side_file_is_its_sessions_also_before_the_session_has_a_transcript() {
    let rig = Rig::on_the_engine().await;
    put(&rig.root.side(S1, "a.txt"), b"saved");
    put(&rig.root.memory("m.md"), b"remembered");
    let not_a_session = rig.root.project().join("notes/n.txt");
    put(&not_a_session, b"noted");
    let mut capture = rig.begin().await;
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.side_files, first.batches, first.lines), (3, 2, 0));
    let own = rig.root.write(S1, steps(0, 1).as_bytes());
    let next = pass_at(&mut capture, 5).await;
    assert_eq!((next.side_files, next.lines), (0, 1));
    assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
    let saved = format!("{S1}/tool-results/a.txt");
    let wanted = [
        side(Some(S1), &saved, "saved"),
        side(None, "memory/m.md", "remembered"),
        side(None, "notes/n.txt", "noted"),
    ];
    assert_eq!(rig.side_files().await, wanted);
    let session = rig.session(S1).await;
    let ledger = rig.rows(Table::StateLedger).await;
    let locators: Vec<_> = ledger
        .iter()
        .filter(|row| common::rig::id_of(row, "target") == session)
        .filter_map(|row| match row.get("payload") {
            Some(superx_jeffe::value::Value::Object(payload)) => text_of(payload, "locator"),
            _ => None,
        })
        .collect();
    assert_eq!(locators, [key(&own)], "where its own transcript is");
}

/// A side file that changes is there in each version seen; one that changes
/// while it is read is read again by the next pass; one that is gone leaves the
/// position the next time that is written.
#[tokio::test]
async fn each_version_of_a_side_file_that_a_pass_sees_is_there_once() {
    let rig = Rig::on_the_engine().await;
    let (a, b) = (rig.root.memory("a.md"), rig.root.memory("b.md"));
    put(&a, b"one");
    put(&b, b"other");
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    put(&a, b"one and two");
    assert_eq!(pass_at(&mut capture, 5).await.side_files, 1);
    assert_eq!(rig.versions(&Owner::Agent).await.len(), 2);

    // It grows after it was looked at and before it is read: at the write of
    // the lines of its session's transcript.
    rig.root.write(S1, steps(0, 1).as_bytes());
    put(&rig.root.side(S1, "c.txt"), b"early");
    let c = rig.root.side(S1, "c.txt");
    let late = c.clone();
    let grow = move || put(&late, b"early and late");
    rig.gate.at(Call::Write, 2, Act::First(Arc::new(grow)));
    assert_eq!(pass_at(&mut capture, 10).await.side_files, 1);
    assert_eq!(pass_at(&mut capture, 15).await.side_files, 1, "read again");
    assert!(!pass_at(&mut capture, 20).await.wrote());

    std::fs::remove_file(&b).expect("gone");
    assert!(!pass_at(&mut capture, 25).await.wrote(), "nothing to write");
    put(&a, b"three");
    assert_eq!(pass_at(&mut capture, 30).await.side_files, 1);
    let versions = rig.versions(&Owner::Agent).await;
    assert_eq!(versions.get(&key(&a)), Some(&version_of(&a)));
    assert_eq!(versions.len(), 1, "the one gone has left it");
    let saved = format!("{S1}/tool-results/c.txt");
    let wanted = [
        side(None, "memory/a.md", "one"),
        side(None, "memory/b.md", "other"),
        side(None, "memory/a.md", "one and two"),
        side(Some(S1), &saved, "early and late"),
        side(Some(S1), &saved, "early and late"),
        side(None, "memory/a.md", "three"),
    ];
    assert_eq!(rig.side_files().await, wanted);
}

/// A root, a folder or a file that cannot be listed or looked at fails alone:
/// the others are captured, it is tried again at its waits, nothing is taken
/// for gone meanwhile, and put right it is captured, once.
#[tokio::test]
async fn what_cannot_be_listed_or_looked_at_fails_alone_and_nothing_is_taken_for_gone() {
    // What fails, and what is captured all the same after it grew.
    for (failing, others) in [
        ("", [0, 0]),
        ("p", [0, 0]),
        ("p/memory", [2, 0]),
        ("p/memory/m.md", [2, 0]),
        ("p/conv-a.jsonl", [1, 1]),
    ] {
        let rig = Rig::on_the_engine().await;
        let paths = [rig.root.transcript("conv-a"), rig.root.transcript("conv-b")];
        paths
            .iter()
            .for_each(|path| put(path, steps(0, 1).as_bytes()));
        put(&rig.root.memory("m.md"), b"early");
        let looks = Looks::default();
        let mut capture = rig.begin().await.over(Arc::new(looks.clone()));
        pass_at(&mut capture, 0).await;
        paths
            .iter()
            .for_each(|path| append(path, steps(1, 1).as_bytes()));
        put(&rig.root.memory("m.md"), b"and late");
        // The root itself without the slash a join of nothing leaves.
        let at: std::path::PathBuf = rig.root.0.join(failing).components().collect();
        looks.fails(&at);
        let report = pass_at(&mut capture, 1).await;
        let got = [report.lines, report.side_files];
        assert_eq!((report.failed, got), (1, others), "{failing}");
        assert_eq!(pass_at(&mut capture, 2).await.failed, 0, "{failing}: waits");
        assert_eq!(pass_at(&mut capture, 3).await.failed, 1, "{failing}");
        looks.forget();
        let rest = pass_at(&mut capture, 7).await;
        let got = [rest.lines, rest.side_files];
        assert_eq!(got, [2 - others[0], 1 - others[1]], "{failing}");
        assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
    }
}

/// A side file that cannot be read fails alone and is recorded; its owner's
/// others are captured, and it is once it can be read.
#[tokio::test]
async fn a_side_file_that_cannot_be_read_fails_alone() {
    let rig = Rig::on_the_engine().await;
    rig.root.write(S1, steps(0, 1).as_bytes());
    for name in ["a", "b", "c"] {
        put(&rig.root.side(S1, name), name.as_bytes());
    }
    let shut = Mode::set(&rig.root.side(S1, "b"), 0o000);
    let mut capture = rig.begin().await;
    let report = pass_at(&mut capture, 0).await;
    let counts = (report.failed, report.side_files, report.lines);
    assert_eq!(counts, (1, 2, 1));
    let errors = rig.events(CAPTURE_ERROR).await;
    let of_it = text_of(&errors[0], "file");
    assert_eq!(
        (errors.len(), of_it),
        (1, Some(key(&rig.root.side(S1, "b"))))
    );
    drop(shut);
    assert_eq!(pass_at(&mut capture, 2).await.side_files, 1);
    let texts = rig.side_files().await.into_iter().filter_map(|f| f.2);
    assert_eq!(texts.collect::<Vec<_>>(), ["a", "c", "b"]);
}

/// Side files are many to a batch; each batch's position names those in it and
/// those before.
#[tokio::test]
async fn side_files_go_many_to_a_batch_with_their_versions_behind_them() {
    let rig = Rig::on_the_engine().await;
    for i in 0..600 {
        put(&rig.root.side(S1, &format!("{i:03}.txt")), b"saved");
    }
    let first = pass_at(&mut rig.begin().await, 0).await;
    assert_eq!((first.side_files, first.batches), (600, 2));
    let positions = rig.positions(&of(S1), &VERSION_TYPE).await;
    let named: Vec<_> = positions
        .iter()
        .map(|p| p.last_processed.as_deref())
        .collect();
    assert_eq!(named, [Some("500"), Some("600")]);
    assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
}

/// A side file one byte larger than allowed is recorded once and not read
/// again, and captured whole when the limit is raised or the file changes; the
/// others go on.
#[tokio::test]
async fn a_side_file_over_the_bound_waits_alone_until_it_or_the_bound_is_another() {
    let rig = Rig::on_the_engine().await;
    let large = rig.root.memory("a.md");
    put(&large, b"12345");
    put(&rig.root.memory("b.md"), b"1234");
    rig.root.write(S1, steps(0, 1).as_bytes());
    let mut capture = rig.begin().await;
    rig.set(&capture, FILE_BYTES_PARAM, int(4)).await;
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.failed, first.side_files, first.lines), (1, 1, 1));
    rig.gate.made();
    for t in [5, 10, 1_000] {
        assert!(!pass_at(&mut capture, t).await.wrote(), "at {t}");
        assert_eq!(rig.gate.made(), [Call::Values], "nothing more at {t}");
    }
    let errors = rig.events(CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert_eq!(
        text_of(&errors[0], "source").as_deref(),
        Some("claude_code")
    );
    let said = text_of(&errors[0], "error");
    assert_eq!(said.as_deref(), Some("the file has 5 bytes, more than 4"));
    put(&large, b"54");
    assert_eq!(pass_at(&mut capture, 1_005).await.side_files, 1, "smaller");
    put(&large, b"123456");
    assert_eq!(pass_at(&mut capture, 1_010).await.failed, 1);
    rig.set(&capture, FILE_BYTES_PARAM, int(6)).await;
    assert_eq!(pass_at(&mut capture, 1_015).await.side_files, 1, "raised");
    let texts = rig.side_files().await.into_iter().filter_map(|f| f.2);
    let texts: Vec<String> = texts.collect();
    assert_eq!(texts, ["1234", "54", "123456"]);
}

/// A link of either kind is not followed; a folder one deeper than allowed
/// fails, alone, is not recorded, and is looked into when the bound is raised.
#[tokio::test]
async fn links_are_not_followed_and_a_folder_too_deep_fails_alone() {
    let rig = Rig::on_the_engine().await;
    let target = Root::new();
    put(&target.0.join("t.txt"), b"not ours");
    put(&rig.root.memory("a.md"), b"at depth 1");
    let link = |from: &str| rig.root.project().join("memory").join(from);
    std::os::unix::fs::symlink(&target.0, link("folder")).expect("a link");
    std::os::unix::fs::symlink(target.0.join("t.txt"), link("file")).expect("a link");
    put(&rig.root.memory("deeper/b.md"), b"at depth 2");
    let mut capture = rig.begin().await;
    rig.set(&capture, FOLDER_DEPTH_PARAM, int(1)).await;
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.found, first.failed, first.side_files), (1, 1, 1));
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    let folders = capture.progress().folders;
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].0, rig.root.project().join("memory/deeper"));
    rig.set(&capture, FOLDER_DEPTH_PARAM, int(2)).await;
    assert_eq!(pass_at(&mut capture, 1).await.side_files, 0, "it waits");
    let next = pass_at(&mut capture, 2).await;
    assert_eq!((next.found, next.failed, next.side_files), (2, 0, 1));
    assert!(capture.progress().folders.is_empty());
}

/// Over many files and passes, with a line of every kind among them: the lines
/// in the files, less the blank, are the rows, one for one; and so are the side
/// files.
#[tokio::test]
async fn every_line_of_many_files_is_one_row_and_every_side_file_one() {
    let rig = Rig::on_the_engine().await;
    let every = [
        step(0, "user", "asked"),
        step(1, "assistant", "answered"),
        step(2, "tool", "gave"),
        step(3, "system", "put there"),
        "{\"type\":\"progress\"}\n".to_string(),
        "{}\n".to_string(),
        "not json\n".to_string(),
        " \n".to_string(),
    ]
    .concat();
    let mut files = Vec::new();
    for session in [S1, S2, S3] {
        files.push(rig.root.transcript(session));
        files.extend((0..3).map(|i| rig.root.subagent(session, &format!("agent-{i}"))));
        put(&rig.root.side(session, "a.txt"), b"saved");
    }
    for path in &files {
        put(path, every.as_bytes());
    }
    let mut capture = rig.begin().await;
    rig.set(&capture, PASS_BYTES_PARAM, int(300)).await;
    let (mut lines, mut blank) = (0, 0);
    // Each file is a few reads long.
    for t in 0..40 {
        for path in files.iter().filter(|_| t == 3) {
            append(path, every.as_bytes());
        }
        let report = pass_at(&mut capture, t).await;
        (lines, blank) = (lines + report.lines, blank + report.blank);
    }
    let files = u64::try_from(files.len()).expect("small");
    assert_eq!((lines, blank), (files * 14, files * 2));
    let messages = rig.rows(Table::Message).await.len();
    let events = rig.events(TRANSCRIPT_EVENT).await.len();
    assert_eq!((messages, events), (12 * 8, 12 * 6 + 3));
    for session in [S1, S2, S3] {
        let ends: Vec<u64> = rig
            .position(session)
            .await
            .values()
            .map(|to| to.offset)
            .collect();
        assert_eq!(ends, [2 * len(&every); 4]);
    }
}
