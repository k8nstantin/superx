//! The log (spec step 14, prove 24), with a subscriber of the test's own.
//! It is the only test in its file: tracing keeps what each log line's
//! place in the code may write for the whole process, and a test of
//! another file running beside it on another thread would change that.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use superx_adapter_antigravity::params::{
    LINE_BYTES_PARAM, PARSED_DEPTH_PARAM, POLL_SECS_PARAM, TRANSCRIPT_PARAM,
};
use superx_adapter_antigravity::report;
use superx_adapter_antigravity::ADAPTER_NAME;

/// What the test's own subscriber writes.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Lines {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("lines")).into_owned()
    }

    fn count(&self, level: &str) -> usize {
        self.text()
            .lines()
            .filter(|l| l.contains(&format!(" {level} ")))
            .count()
    }

    /// The one line that holds `message`, which carries every one of
    /// `fields`.
    fn one_with(&self, message: &str, fields: &[&str]) {
        let text = self.text();
        let said: Vec<_> = text.lines().filter(|l| l.contains(message)).collect();
        let [line] = said[..] else {
            panic!("one line with {message:?}: {said:?}");
        };
        for field in fields {
            assert!(line.contains(field), "{field:?} in {line:?}");
        }
    }
}

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lines").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

const SECRET: &str = "made-up-words-that-never-reach-the-log";

/// Prove 24, whole: each part below on a root of its own, and no line of
/// them all holds a fixture line's text.
#[tokio::test]
async fn the_log_says_what_happened_with_every_field_and_no_content() {
    let lines = Lines::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(lines.clone())
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::new(format!(
            "{ADAPTER_NAME}=debug"
        )))
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    quiet_when_idle_and_a_warning_for_each_try(&lines).await;
    the_lines_about_one_transcript_carry_every_field(&lines).await;
    a_try_that_wrote_and_then_failed_is_counted(&lines).await;
    a_refused_value_and_a_line_too_long_are_said_once(&lines).await;
    assert!(
        !lines.text().contains(SECRET),
        "no line holds a fixture line's text"
    );
}

/// An idle pass writes nothing at info or above; a pass that wrote writes
/// one info line; a standing failure writes as many warn lines as tries.
async fn quiet_when_idle_and_a_warning_for_each_try(lines: &Lines) {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", step(0, "USER_INPUT", SECRET).as_bytes());
    let shut = root.write("conv-b", step(0, "USER_INPUT", SECRET).as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let mut tries = 0;
    for t in (0..=40).step_by(5) {
        let (info, warn) = (lines.count("INFO"), lines.count("WARN"));
        let report = pass_at(&kernel, &mut capture, t).await;
        report::log(&report, Duration::ZERO);
        tries += report.failed;
        assert_eq!(
            lines.count("INFO") - info,
            usize::from(report.wrote()),
            "one info line for a pass that wrote, none for an idle one, at {t}"
        );
        assert_eq!(
            lines.count("WARN") - warn,
            usize::try_from(report.failed).expect("small"),
            "a warn line for each try, at {t}"
        );
    }
    assert_eq!(tries, 4, "tried at 0, 5, 15 and 35");
    assert!(lines.count("DEBUG") > 0, "the idle passes, at debug");
    let file = format!("file={}", shut.display());
    lines.one_with(
        "retry_in_secs=20",
        &["WARN", "conversation=conv-b", &file, "error="],
    );
}

/// A line kept as its text alone, a transcript replaced and one moved each
/// say the conversation, the file, the offset, and the depth or the sizes.
async fn the_lines_about_one_transcript_carry_every_field(lines: &Lines) {
    let kernel = kernel().await;
    let root = Root::new();
    let deep = format!("{{\"content\":\"{SECRET}\",\"d\":{{\"e\":1}}}}\n");
    let path = root.write("conv-d", format!("{}{deep}", steps(0, 1)).as_bytes());
    let file = format!("file={}", path.display());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), PARSED_DEPTH_PARAM, int(1)).await;
    pass_at(&kernel, &mut capture, 0).await;
    let offset = format!("offset={}", steps(0, 1).len());
    let of_deep = ["conversation=conv-d", &file, &offset, "depth=2"];
    lines.one_with("line kept as its text alone", &of_deep);

    let whole = format!("offset={}", steps(0, 1).len() + deep.len());
    put(&path, b"\n");
    pass_at(&kernel, &mut capture, 5).await;
    let of_replaced = ["conversation=conv-d", &file, &whole, "size=1"];
    lines.one_with("shorter than captured", &of_replaced);

    let other = root.0.join("brain/conv-d/other.jsonl");
    put(&other, b"\n\n");
    let pattern = string("brain/*/other.jsonl");
    set(&kernel, capture.entity(), TRANSCRIPT_PARAM, pattern).await;
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut restarted, 0).await;
    let (new, old) = (
        format!("file={}", other.display()),
        format!("saved_file={}", path.display()),
    );
    let of_moved = ["conversation=conv-d", &new, &old, "offset=1", "size=2"];
    lines.one_with("the cursor names another file", &of_moved);
}

/// A pass in which one try wrote rows and then failed reports those rows;
/// and a failure that could not be recorded says that and no more.
async fn a_try_that_wrote_and_then_failed_is_counted(lines: &Lines) {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-e", steps(0, 5).as_bytes());
    let seam = Seam::new(&kernel);
    seam.at("message", 4, Act::Fail);
    seam.at("event", 1, Act::Fail);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let report = pass_at(&seam, &mut capture, 0).await;
    report::log(&report, Duration::ZERO);
    let bytes = format!("bytes={}", steps(0, 5).len());
    let counts = ["INFO", "transcripts=1", "cursors=1", "failed=1", &bytes];
    lines.one_with("lines=3", &counts);
    let file = format!("file={}", path.display());
    let unrecorded = ["WARN", "conversation=conv-e", &file, "error="];
    lines.one_with("a capture_error could not be written", &unrecorded);
}

/// A refused value is named once, when it first appears; a line longer than
/// the bound is one warn line and no retry.
async fn a_refused_value_and_a_line_too_long_are_said_once(lines: &Lines) {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-f", step(0, "USER_INPUT", SECRET).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let entity = capture.entity().clone();
    set(&kernel, &entity, TRANSCRIPT_PARAM, string("no-star")).await;
    set(&kernel, &entity, POLL_SECS_PARAM, string("often")).await;
    for t in [0, 5, 10] {
        let report = pass_at(&kernel, &mut capture, t).await;
        report::log(&report, Duration::ZERO);
    }
    let pattern = format!("parameter=\"{TRANSCRIPT_PARAM}\"");
    lines.one_with(&pattern, &["WARN", "stops_capture=true"]);
    let poll = format!("parameter=\"{POLL_SECS_PARAM}\"");
    lines.one_with(&poll, &["WARN", "stops_capture=false"]);
    let fallback = string("brain/*/.system_generated/logs/transcript_full.jsonl");
    set(&kernel, &entity, TRANSCRIPT_PARAM, fallback).await;
    set(&kernel, &entity, LINE_BYTES_PARAM, int(10)).await;
    for t in [15, 20, 1000] {
        pass_at(&kernel, &mut capture, t).await;
    }
    lines.one_with(
        "waits at a line longer",
        &["WARN", "conversation=conv-f", "byte 0"],
    );
}
