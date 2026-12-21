//! The log (spec step 14, prove 24), with a subscriber of the test's own.
//! It is the only test in its file: tracing keeps what each log line's
//! place in the code may write for the whole process, and a test of
//! another file running beside it on another thread would change that.
#![cfg(test)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use superx_adapter_antigravity::params::{PARSED_DEPTH_PARAM, TRANSCRIPT_PARAM};
use superx_adapter_antigravity::report::log_pass;
use superx_adapter_antigravity::ADAPTER_NAME;

/// What the test's own subscriber writes.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Lines {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("lines")).into_owned()
    }

    /// The first line that holds `message`.
    fn line(&self, message: &str) -> String {
        self.text()
            .lines()
            .find(|l| l.contains(message))
            .unwrap_or_else(|| panic!("no line says: {message}"))
            .to_string()
    }

    fn count(&self, level: &str) -> usize {
        self.text()
            .lines()
            .filter(|l| l.contains(&format!(" {level} ")))
            .count()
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

/// Prove 24: an idle pass writes nothing at info or above; a pass that
/// wrote rows writes one info line with its counts; a standing failure
/// writes as many warn lines as tries; no line holds a fixture line's text;
/// and the lines for a failed try, a line kept as its text alone, a
/// transcript replaced and a transcript moved carry every field step 13
/// names for them.
#[tokio::test]
async fn the_log_is_quiet_when_idle_counts_what_was_written_and_warns_once_a_try() {
    let lines = Lines::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(lines.clone())
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::new(format!(
            "{ADAPTER_NAME}=debug"
        )))
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    let kernel = kernel().await;
    let root = Root::new();
    let secret = "made-up-words-that-never-reach-the-log";
    root.write("conv-a", step(0, "USER_INPUT", secret).as_bytes());
    let shut = root.write("conv-b", step(0, "USER_INPUT", secret).as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let mut tries = 0;
    for t in (0..=40).step_by(5) {
        let (info, warn) = (lines.count("INFO"), lines.count("WARN"));
        let report = pass_at(&kernel, &mut capture, t).await;
        log_pass(&report, Duration::ZERO);
        tries += report.failed;
        let wrote_info = lines.count("INFO") - info;
        if report.wrote() {
            assert_eq!(
                wrote_info, 1,
                "one info line for the pass that wrote, at {t}"
            );
            assert!(lines.text().contains("lines=1"));
        } else {
            assert_eq!(wrote_info, 0, "an idle pass is silent at info, at {t}");
        }
        assert_eq!(
            lines.count("WARN") - warn,
            usize::try_from(report.failed).expect("small"),
            "a warn line for each try, at {t}"
        );
    }
    assert_eq!(tries, 4, "tried at 0, 5, 15 and 35");
    assert!(lines.count("DEBUG") > 0, "the idle passes, at debug");
    let failed = lines.line("a transcript failed this pass");
    for field in ["conversation=conv-b", "file=", "error=", "retry_in_secs="] {
        assert!(failed.contains(field), "{field} in: {failed}");
    }

    // The three info lines of step 13, each with every field it names.
    set(&kernel, capture.entity(), PARSED_DEPTH_PARAM, int(1)).await;
    let deep = "{\"type\":\"GENERIC\",\"content\":\"made-up\",\"d\":{\"e\":1}}\n";
    let c = root.write("conv-c", format!("{deep}{deep}").as_bytes());
    pass_at(&kernel, &mut capture, 100).await;
    let kept = lines.line("line kept as its text alone");
    for field in ["conversation=conv-c", "file=", "offset=", "depth="] {
        assert!(kept.contains(field), "{field} in: {kept}");
    }
    put(&c, deep.as_bytes());
    pass_at(&kernel, &mut capture, 105).await;
    let replaced = lines.line("the transcript is shorter than captured");
    for field in ["conversation=conv-c", "file=", "offset=", "size="] {
        assert!(replaced.contains(field), "{field} in: {replaced}");
    }
    put(&root.0.join("brain/conv-c/other.jsonl"), deep.as_bytes());
    let pattern = string("brain/*/other.jsonl");
    set(&kernel, capture.entity(), TRANSCRIPT_PARAM, pattern).await;
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut restarted, 0).await;
    let moved = lines.line("the cursor names another file");
    for field in ["conversation=conv-c", "file=", "saved_file=", "offset="] {
        assert!(moved.contains(field), "{field} in: {moved}");
    }
    assert!(
        !lines.text().contains(secret) && !lines.text().contains("made-up"),
        "no line holds a fixture line's text"
    );
}
