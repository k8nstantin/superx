//! Tests of a pass, against a kernel on the in-memory engine, with fixture
//! transcripts of made-up content in a scratch root (spec step 11).

mod common;

use std::os::unix::fs::PermissionsExt as _;

use common::*;
use superx_adapter_antigravity::capture::{Capture, Outcome, CAPTURE_ERROR, REPLACED, TRANSCRIPT_EVENT, UNPARSED};
use superx_adapter_antigravity::params::{self, NAMES, PASS_BYTES_PARAM, ROLES_PARAM, TRANSCRIPT_PARAM};
use superx_adapter_antigravity::{status, ADAPTER_NAME};
use superx_kernel::types::{Object, Value};
use superx_kernel::{ModuleStatus, NodeKind};

#[tokio::test]
async fn every_line_is_one_row_once_in_file_order_with_its_text_exact() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let lines = [
        step(0, "USER_INPUT", "hello"),
        step(1, "PLANNER_RESPONSE", "a reply"),
        "this line is not json\n".to_string(),
        step(2, "GENERIC", "a tool step"),
        "   \n".to_string(),
        step(3, "CHECKPOINT", ""),
    ];
    root.write("conv-a", lines.concat().as_bytes());
    let report = pass(&kernel, &mut Capture::new()).await;
    assert_eq!((report.outcome, report.lines, report.failed.len()), (Outcome::Ran, 5, 0), "four messages and one unparsed line");
    let s = session(&kernel, "conv-a").await;
    let want: Vec<String> = [&lines[0], &lines[1], &lines[3], &lines[5]].iter().map(|l| l.trim_end_matches('\n').to_string()).collect();
    assert_eq!(texts(&kernel, &s).await, want, "each message's raw_text is its line exactly, in file order");
    assert_eq!(roles(&kernel, &s).await, ["user", "assistant", "tool", "system"]);
    let unparsed = events(&kernel, TRANSCRIPT_EVENT).await;
    assert_eq!(unparsed.len(), 1);
    assert_eq!(text_of(&unparsed[0], "kind").as_deref(), Some(UNPARSED));
    assert_eq!(text_of(&unparsed[0], "raw_text").as_deref(), Some("this line is not json"));
    assert_eq!(text_of(&unparsed[0], "session").as_deref(), Some("conv-a"));
    let total: u64 = lines.iter().map(|l| l.len() as u64).sum();
    assert_eq!(cursor(&kernel, &s).await, (total, 5), "the cursor at the file's end, with the rows written");
}

#[tokio::test]
async fn a_line_left_waiting_is_captured_once_whole_and_a_step_appended_twice_twice() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let first = step(0, "USER_INPUT", "hi");
    let half = r#"{"step_index":1,"type":"PLANNER_RESPONSE","content":"half"#;
    let path = root.write("c", format!("{first}{half}").as_bytes());
    let mut capture = Capture::new();
    pass(&kernel, &mut capture).await;
    let s = session(&kernel, "c").await;
    assert_eq!(texts(&kernel, &s).await, [first.trim_end()], "the line without its newline waits");
    append(&path, b" written\"}\n");
    pass(&kernel, &mut capture).await;
    let whole = format!("{half} written\"}}");
    assert_eq!(texts(&kernel, &s).await, [first.trim_end(), whole.as_str()], "once, whole");
    let background = step(2, "GENERIC", "a background tool step");
    append(&path, background.as_bytes());
    append(&path, step(3, "PLANNER_RESPONSE", "between").as_bytes());
    append(&path, background.as_bytes());
    pass(&kernel, &mut capture).await;
    let got = texts(&kernel, &s).await;
    assert_eq!(got.iter().filter(|t| **t == background.trim_end()).count(), 2, "a step Antigravity appended twice is two rows");
    assert_eq!(got.len(), 5);
}

#[tokio::test]
async fn a_restart_resumes_at_the_saved_offset_with_no_row_twice_and_none_missing() {
    let kernel = kernel().await;
    let root = Root::new();
    let entity = adapter(&kernel, &root).await;
    kernel.set_parameter(entity, PASS_BYTES_PARAM, int(40)).await.expect("small reads");
    let lines: Vec<String> = (0..12).map(|i| step(i, "USER_INPUT", &format!("line {i}"))).collect();
    root.write("c", lines.concat().as_bytes());
    let first = pass(&kernel, &mut Capture::new()).await;
    assert!(first.more, "a read of 40 bytes leaves bytes to take");
    assert!(first.lines < 12);
    // Each restart is a new memory: it reads its place from the cursor.
    let mut passes = 1;
    while count(&kernel, "message").await < 12 {
        pass(&kernel, &mut Capture::new()).await;
        passes += 1;
        assert!(passes < 50, "it reaches the end");
    }
    let s = session(&kernel, "c").await;
    let want: Vec<String> = lines.iter().map(|l| l.trim_end().to_string()).collect();
    assert_eq!(texts(&kernel, &s).await, want, "no row twice, none missing");
    assert_eq!(cursor(&kernel, &s).await.1, 12, "the cursor's lines is the count of rows");
    assert_eq!(pass(&kernel, &mut Capture::new()).await.lines, 0, "a restart at the end writes nothing");
}

#[tokio::test]
async fn a_transcript_that_shrank_is_recorded_and_read_again_from_its_start() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let long = [step(0, "USER_INPUT", "one"), step(1, "PLANNER_RESPONSE", "two")].concat();
    root.write("c", long.as_bytes());
    let mut capture = Capture::new();
    pass(&kernel, &mut capture).await;
    let short = step(0, "USER_INPUT", "new");
    root.write("c", short.as_bytes());
    pass(&kernel, &mut capture).await;
    let replaced: Vec<Object> = events(&kernel, TRANSCRIPT_EVENT).await.into_iter().filter(|o| text_of(o, "kind").as_deref() == Some(REPLACED)).collect();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].get("saved_offset"), Some(&int(long.len() as i64)));
    assert_eq!(replaced[0].get("size"), Some(&int(short.len() as i64)));
    let s = session(&kernel, "c").await;
    assert_eq!(texts(&kernel, &s).await.last().map(String::as_str), Some(short.trim_end()));
    assert_eq!(cursor(&kernel, &s).await, (short.len() as u64, 1), "read again from its start");
}

#[tokio::test]
async fn two_conversations_are_two_sessions_each_with_its_own_cursor() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let a = step(0, "USER_INPUT", "in a");
    let b = [step(0, "USER_INPUT", "in b"), step(1, "PLANNER_RESPONSE", "b replies")].concat();
    root.write("conv-a", a.as_bytes());
    root.write("conv-b", b.as_bytes());
    pass(&kernel, &mut Capture::new()).await;
    let (sa, sb) = (session(&kernel, "conv-a").await, session(&kernel, "conv-b").await);
    assert_ne!(sa, sb);
    assert_eq!(cursor(&kernel, &sa).await, (a.len() as u64, 1));
    assert_eq!(cursor(&kernel, &sb).await, (b.len() as u64, 2));
}

#[tokio::test]
async fn a_missing_root_and_an_empty_brain_capture_nothing_and_fail_nothing() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let before = counts(&kernel).await;
    let none = pass(&kernel, &mut Capture::new()).await;
    assert_eq!((none.outcome, none.lines, none.failed.len()), (Outcome::Ran, 0, 0), "an empty root");
    std::fs::create_dir_all(root.0.join("brain")).expect("empty brain");
    assert_eq!(pass(&kernel, &mut Capture::new()).await.lines, 0);
    std::fs::remove_dir_all(&root.0).expect("the root gone");
    let gone = pass(&kernel, &mut Capture::new()).await;
    assert_eq!((gone.lines, gone.failed.len()), (0, 0), "a root that does not exist");
    assert_eq!(counts(&kernel).await, before, "nothing written");
}

#[tokio::test]
async fn one_transcript_that_cannot_be_read_fails_alone() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let locked = root.write("conv-a", step(0, "USER_INPUT", "locked").as_bytes());
    root.write("conv-b", step(0, "USER_INPUT", "readable").as_bytes());
    // A file that cannot be opened for reading. (A folder where the file
    // should be is no transcript at all: step 4 keeps files only.)
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("lock");
    let report = pass(&kernel, &mut Capture::new()).await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).expect("unlock");
    assert_eq!(report.failed, ["conv-a"]);
    assert_eq!(texts(&kernel, &session(&kernel, "conv-b").await).await.len(), 1, "the other is captured");
    let errors = events(&kernel, CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert_eq!(text_of(&errors[0], "source").as_deref(), Some("antigravity/conv-a"), "it names the first");
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("transcript_full.jsonl")));
}

#[tokio::test]
async fn a_write_that_fails_mid_read_writes_no_line_twice_and_the_next_pass_takes_the_rest() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let lines: Vec<String> = (0..5).map(|i| step(i, "USER_INPUT", &format!("line {i}"))).collect();
    root.write("c", lines.concat().as_bytes());
    let mut capture = Capture::new();
    let failing = Seam::new(&kernel, 3);
    let report = pass_through(&kernel, &failing, &mut capture).await;
    assert_eq!(report.failed, ["c"]);
    let s = session(&kernel, "c").await;
    assert_eq!(texts(&kernel, &s).await.len(), 2, "the lines before the one that failed");
    assert_eq!(cursor(&kernel, &s).await, ((lines[0].len() + lines[1].len()) as u64, 2), "their cursor written");
    pass(&kernel, &mut capture).await;
    let want: Vec<String> = lines.iter().map(|l| l.trim_end().to_string()).collect();
    assert_eq!(texts(&kernel, &s).await, want, "the failed line and those after it, and none twice");
}

#[tokio::test]
async fn disabled_a_pass_captures_nothing_and_enabled_again_it_resumes() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let path = root.write("c", step(0, "USER_INPUT", "before").as_bytes());
    let mut capture = Capture::new();
    pass(&kernel, &mut capture).await;
    kernel.set_module_status(NodeKind::Adapter, ADAPTER_NAME, ModuleStatus::Disabled).await.expect("disable");
    append(&path, step(1, "USER_INPUT", "while disabled").as_bytes());
    let off = pass(&kernel, &mut capture).await;
    assert_eq!((off.outcome, off.lines), (Outcome::Disabled, 0));
    kernel.set_module_status(NodeKind::Adapter, ADAPTER_NAME, ModuleStatus::Enabled).await.expect("enable");
    let on = pass(&kernel, &mut capture).await;
    assert_eq!((on.outcome, on.lines), (Outcome::Ran, 1), "it resumes at the saved offset");
    assert_eq!(texts(&kernel, &session(&kernel, "c").await).await.len(), 2);
}

#[tokio::test]
async fn quiet_when_idle_a_second_pass_makes_no_write_and_no_call_for_any_transcript() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    root.write("a", step(0, "USER_INPUT", "x").as_bytes());
    root.write("b", step(0, "USER_INPUT", "y").as_bytes());
    let mut capture = Capture::new();
    pass(&kernel, &mut capture).await;
    assert_eq!(capture.first_sights(), 2);
    let before = counts(&kernel).await;
    let seam = Seam::new(&kernel, 0);
    let idle = pass_through(&kernel, &seam, &mut capture).await;
    assert_eq!(idle.lines, 0);
    assert_eq!(seam.calls(), 0, "no write");
    assert_eq!(capture.first_sights(), 2, "no transcript read from the database again");
    assert_eq!(counts(&kernel).await, before, "no row");
}

#[tokio::test]
async fn parameters_of_the_wrong_shape_are_refused_and_set_ones_change_what_a_pass_does() {
    let kernel = kernel().await;
    let root = Root::new();
    let entity = adapter(&kernel, &root).await;
    for name in NAMES {
        let wrong = if name == params::ROOT_PARAM { int(7) } else { Value::String("*/*".to_string()) };
        kernel.set_parameter(entity.clone(), name, wrong).await.expect("set");
    }
    let refused = params::resolve(&kernel).await.expect("resolve");
    assert_eq!(refused.refused().map(|s| s.name).collect::<Vec<_>>(), NAMES, "each refused by name");
    assert_eq!(refused.params, params::fallback(params::home().as_deref()).params, "each runs on its fallback");

    let entity = adapter(&kernel, &root).await;
    let mut moved_roles = Object::new();
    moved_roles.insert("USER_INPUT".to_string(), Value::String("operator".to_string()));
    moved_roles.insert("*".to_string(), Value::String("system".to_string()));
    kernel.set_parameter(entity.clone(), ROLES_PARAM, Value::Object(moved_roles)).await.expect("roles");
    kernel.set_parameter(entity.clone(), TRANSCRIPT_PARAM, Value::String("convs/*/t.jsonl".to_string())).await.expect("pattern");
    for name in [params::POLL_SECS_PARAM, PASS_BYTES_PARAM, params::CALL_SECS_PARAM] {
        kernel.set_parameter(entity.clone(), name, int(5)).await.expect("set");
    }
    root.write("ignored", step(0, "USER_INPUT", "under the old pattern").as_bytes());
    let moved = root.0.join("convs/new/t.jsonl");
    std::fs::create_dir_all(moved.parent().expect("parent")).expect("folders");
    std::fs::write(&moved, step(0, "USER_INPUT", "under the new pattern")).expect("write");
    let report = pass(&kernel, &mut Capture::new()).await;
    assert_eq!(report.lines, 1, "only the transcript the new pattern finds");
    let s = session(&kernel, "new").await;
    assert_eq!(roles(&kernel, &s).await, ["operator"], "the type moved to its new role");
}

#[tokio::test]
async fn status_gives_each_transcripts_place_and_writes_no_row() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let a = [step(0, "USER_INPUT", "a"), step(1, "PLANNER_RESPONSE", "b")].concat();
    root.write("c", a.as_bytes());
    let before = counts(&kernel).await;
    let fresh = status::gather(&kernel).await.expect("status");
    assert_eq!(counts(&kernel).await, before, "status writes no row");
    assert_eq!(fresh.transcripts.len(), 1);
    let t = &fresh.transcripts[0];
    assert_eq!((t.conversation.as_str(), t.size, t.offset, t.lines, t.unread()), ("c", a.len() as u64, 0, 0, a.len() as u64), "before any capture");
    pass(&kernel, &mut Capture::new()).await;
    let after = counts(&kernel).await;
    let done = status::gather(&kernel).await.expect("status");
    assert_eq!(counts(&kernel).await, after, "status writes no row");
    let t = &done.transcripts[0];
    assert_eq!((t.offset, t.lines, t.unread()), (a.len() as u64, 2, 0), "wholly captured");
    let json = status::as_json(None, &done);
    assert_eq!(json["transcripts"][0]["unread"], 0);
    assert_eq!(json["running"], false);
    assert_eq!(json["parameters"].as_array().map(Vec::len), Some(NAMES.len()));
}

#[tokio::test]
async fn registered_as_an_adapter_the_kernels_boot_still_succeeds_and_still_finds_it() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let report = superx_kernel::boot(&kernel).await.expect("boot returns Ok");
    assert!(!format!("{report:?}").contains(ADAPTER_NAME), "boot starts only what is compiled into it");
    assert!(kernel.find_module_by_name(NodeKind::Adapter, ADAPTER_NAME).await.expect("lookup").is_some());
}

#[tokio::test]
async fn transcripts_are_opened_for_reading_only_and_no_test_root_is_a_real_one() {
    let kernel = kernel().await;
    let root = Root::new();
    assert!(root.0.starts_with(std::env::temp_dir()), "a scratch root");
    if let Some(home) = params::home() {
        assert!(!root.0.starts_with(home.join(".gemini")), "never a real Antigravity root");
    }
    adapter(&kernel, &root).await;
    let path = root.write("c", step(0, "USER_INPUT", "read only").as_bytes());
    let folder = path.parent().expect("parent").to_path_buf();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).expect("read-only file");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).expect("read-only folder");
    let report = pass(&kernel, &mut Capture::new()).await;
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("restore");
    assert_eq!((report.lines, report.failed.len()), (1, 0), "captured from a file and folder it cannot write");
    let names: Vec<String> = std::fs::read_dir(&folder).expect("list").map(|e| e.expect("entry").file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["transcript_full.jsonl"], "nothing created beside it");
}

#[tokio::test]
async fn a_line_that_is_not_valid_utf8_is_marked_lossy_and_the_lines_after_it_are_captured() {
    let kernel = kernel().await;
    let root = Root::new();
    adapter(&kernel, &root).await;
    let mut bytes = b"{\"content\":\"\xff\"}\n".to_vec();
    bytes.extend(step(1, "USER_INPUT", "after").as_bytes());
    root.write("c", &bytes);
    pass(&kernel, &mut Capture::new()).await;
    let unparsed = events(&kernel, TRANSCRIPT_EVENT).await;
    assert_eq!(unparsed.len(), 1);
    assert_eq!(unparsed[0].get("lossy"), Some(&Value::Bool(true)));
    assert_eq!(text_of(&unparsed[0], "raw_text").as_deref(), Some("{\"content\":\"\u{FFFD}\"}"));
    assert_eq!(texts(&kernel, &session(&kernel, "c").await).await.len(), 1, "the line after it");
}
