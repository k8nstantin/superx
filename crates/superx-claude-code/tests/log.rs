//! The log, with a subscriber of the test's own.
//! It is the only test in its file: tracing keeps what each log line's
//! place in the code may write for the whole process, and a test of
//! another file running beside it on another thread would change that.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::gate::Act;
use common::rig::{pass_at, Rig, PASSWORD};
use common::*;
use superx_claude_code::params::{
    FILE_BYTES_PARAM, FOLDER_DEPTH_PARAM, LINE_BYTES_PARAM, PARSED_DEPTH_PARAM, POLL_SECS_PARAM,
    ROOT_PARAM,
};
use superx_claude_code::report;
use superx_claude_code::ADAPTER_NAME;
use superx_jeffe::Call;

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

/// Each part below on a root of its own, and no line of them all holds a
/// fixture line's text or the password.
#[tokio::test]
async fn the_log_says_what_happened_with_every_field_and_no_content() {
    let lines = Lines::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(lines.clone())
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::new(format!(
            "{ADAPTER_NAME}=debug,superx_jeffe=debug"
        )))
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    quiet_when_idle_and_a_warning_for_each_try(&lines).await;
    the_lines_about_one_transcript_carry_every_field(&lines).await;
    a_try_that_wrote_and_then_failed_is_counted(&lines).await;
    a_batch_found_written_and_a_set_that_failed_are_said(&lines).await;
    a_refused_value_and_a_line_too_long_are_said_once(&lines).await;
    a_folder_and_a_side_file_that_fail_are_said(&lines).await;
    let text = lines.text();
    assert!(!text.contains(SECRET), "a fixture line's text");
    assert!(!text.contains(PASSWORD), "the password");
}

/// An idle pass writes nothing at info or above; a pass that wrote or failed
/// writes one info line; a standing failure as many warnings as tries.
async fn quiet_when_idle_and_a_warning_for_each_try(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-a", step(0, "user", SECRET).as_bytes());
    let shut = step(0, "user", SECRET);
    let shut = rig.root.write("conv-b", shut.as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let mut capture = rig.begin().await;
    let mut tries = 0;
    for t in 0..=20 {
        let (info, warn) = (lines.count("INFO"), lines.count("WARN"));
        let report = pass_at(&mut capture, t).await;
        report::log(&report, Duration::ZERO);
        tries += report.failed;
        assert_eq!(
            lines.count("INFO") - info,
            usize::from(report.wrote() || report.failed > 0),
            "one info line for a pass that did something, none for an idle one, at {t}"
        );
        assert_eq!(
            lines.count("WARN") - warn,
            usize::try_from(report.failed).expect("small"),
            "a warn line for each try, at {t}"
        );
    }
    assert_eq!(tries, 4, "tried at 0, 2, 6 and 14");
    assert!(lines.count("DEBUG") > 0, "the idle passes, at debug");
    let file = format!("file={}", shut.display());
    lines.one_with(
        "retry_in_secs=16",
        &["WARN", "session=\"conv-b\"", &file, "error="],
    );
}

/// A line kept as its text alone and a transcript replaced each say the
/// session, the file, the offset, and why or the sizes.
async fn the_lines_about_one_transcript_carry_every_field(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    let deep = format!("{{\"type\":\"assistant\",\"content\":\"{SECRET}\",\"d\":{{\"e\":1}}}}\n");
    let flat = "{\"type\":\"mode\"}\n";
    let bytes = format!("{flat}{deep}");
    let path = rig.root.write("conv-d", bytes.as_bytes());
    let file = format!("file={}", path.display());
    let mut capture = rig.begin().await;
    rig.set(&capture, PARSED_DEPTH_PARAM, int(1)).await;
    pass_at(&mut capture, 0).await;
    let offset = format!("offset={}", flat.len());
    let why = "why=it nests deeper than 1 levels";
    let of_deep = ["session=\"conv-d\"", &file, &offset, why];
    lines.one_with("line kept as its text alone", &of_deep);

    let whole = format!(" offset={}", bytes.len());
    put(&path, b"\n");
    pass_at(&mut capture, 5).await;
    let of_replaced = ["session=\"conv-d\"", &file, &whole, "size=1"];
    lines.one_with("shorter than captured", &of_replaced);
}

/// A pass in which one try wrote rows and then failed reports those rows;
/// and a failure that could not be recorded says that and no more.
async fn a_try_that_wrote_and_then_failed_is_counted(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    let bytes = steps(0, 600);
    let path = rig.root.write("conv-e", bytes.as_bytes());
    let mut capture = rig.begin().await;
    // The sessions; 500 lines; then the rest, and the record of its failure.
    let acts = [Act::Pass, Act::Pass, Act::Refuse, Act::Conflict];
    rig.gate.next(Call::Write, acts);
    let report = pass_at(&mut capture, 0).await;
    report::log(&report, Duration::ZERO);
    let bytes = format!("bytes={}", bytes.len());
    let counts = ["INFO", "transcripts=1", "batches=1", "failed=1", &bytes];
    lines.one_with("lines=500", &counts);
    let file = format!("file={}", path.display());
    let unrecorded = ["WARN", "session=\"conv-e\"", &file, "error="];
    lines.one_with("a capture_error could not be written", &unrecorded);
}

/// A batch that had been written after all is said with where it reached; new
/// sessions that could not be asked for are one warning together.
async fn a_batch_found_written_and_a_set_that_failed_are_said(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-g", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 2, Act::LoseAnswer);
    pass_at(&mut capture, 0).await;
    pass_at(&mut capture, 5).await;
    let file = format!("file={}", path.display());
    let offset = format!("offset={}", steps(0, 2).len());
    let of_it = ["INFO", "session=\"conv-g\"", &file, &offset, "rows=2"];
    lines.one_with("had been written", &of_it);
    for new in ["conv-h", "conv-i"] {
        rig.root.write(new, steps(0, 1).as_bytes());
    }
    rig.gate.next(Call::Positions, [Act::Refuse]);
    pass_at(&mut capture, 10).await;
    let of_set = ["WARN", "sessions=2", "error=", "retry_in_secs=2"];
    lines.one_with("new sessions and their positions could not be had", &of_set);
}

/// A refused value is named once, when it first appears; a line longer than
/// the bound is one warn line and no retry.
async fn a_refused_value_and_a_line_too_long_are_said_once(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-f", step(0, "user", SECRET).as_bytes());
    let mut capture = rig.begin().await;
    rig.set(&capture, ROOT_PARAM, string("")).await;
    rig.set(&capture, POLL_SECS_PARAM, string("often")).await;
    for t in [0, 5, 10] {
        let report = pass_at(&mut capture, t).await;
        report::log(&report, Duration::ZERO);
    }
    let pattern = format!("parameter=\"{ROOT_PARAM}\"");
    lines.one_with(&pattern, &["WARN", "stops_capture=true"]);
    let poll = format!("parameter=\"{POLL_SECS_PARAM}\"");
    lines.one_with(&poll, &["WARN", "stops_capture=false"]);
    let right = string(&rig.root.0.to_string_lossy());
    rig.set(&capture, ROOT_PARAM, right).await;
    rig.set(&capture, LINE_BYTES_PARAM, int(10)).await;
    for t in [15, 20, 1000] {
        pass_at(&mut capture, t).await;
    }
    let of_line = format!("parameter=\"{LINE_BYTES_PARAM}\"");
    lines.one_with(&of_line, &["WARN", "session=\"conv-f\"", "byte 0"]);
}

/// A folder that cannot be listed and a side file too large are a warning
/// each, which names them and what happens next; a pass that captured side
/// files counts them.
async fn a_folder_and_a_side_file_that_fail_are_said(lines: &Lines) {
    let rig = Rig::on_the_engine().await;
    put(&rig.root.memory("a.md"), SECRET.as_bytes());
    put(&rig.root.side(S1, "a.txt"), b"small");
    let deep = rig.root.memory("one/two/b.md");
    put(&deep, SECRET.as_bytes());
    let mut capture = rig.begin().await;
    rig.set(&capture, FILE_BYTES_PARAM, int(5)).await;
    rig.set(&capture, FOLDER_DEPTH_PARAM, int(2)).await;
    let report = pass_at(&mut capture, 0).await;
    report::log(&report, Duration::ZERO);
    let folder = deep.parent().expect("its folder").display().to_string();
    let of_folder = ["WARN", "error=", "retry_in_secs=2"];
    lines.one_with(&format!("folder={folder} "), &of_folder);
    let file = format!("file={}", rig.root.memory("a.md").display());
    let of_file = format!("parameter=\"{FILE_BYTES_PARAM}\"");
    lines.one_with(&of_file, &["WARN", &file, "error=the file has"]);
    lines.one_with("side_files=1", &["INFO", "transcripts=0", "failed=2"]);
}
