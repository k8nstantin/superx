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
use superx_adapter_antigravity::capture::log_pass;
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
/// writes as many warn lines as tries; no line holds a fixture line's text.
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
    assert!(
        !lines.text().contains(secret),
        "no line holds a fixture line's text"
    );
}
