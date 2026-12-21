//! Tests of the loop, the registry and the pid file (spec step 14),
//! against a kernel on the in-memory engine. The tests that wait pause
//! tokio's clock once their kernel is built: no test sleeps or reads the
//! real clock. Each test names the prove of the spec it is.
#![cfg(test)]

mod common;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use superx_adapter_antigravity::capture::CAPTURE_ERROR;
use superx_adapter_antigravity::daemon::{self, serve, Ending, PidFile};
use superx_adapter_antigravity::instance::Instance;
use superx_adapter_antigravity::params::CALL_SECS_PARAM;
use superx_adapter_antigravity::ADAPTER_NAME;
use superx_kernel::NodeKind;
use tokio::sync::watch;
use tokio::time::Instant;

const BOUND: Duration = Duration::from_secs(2);

/// Prove 14: a call that never answers is cut at the time limit: that
/// transcript has failed, the other is captured, and the pass returns.
#[tokio::test]
async fn a_call_that_never_answers_is_cut_at_the_time_limit() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    set(&kernel, capture.entity(), CALL_SECS_PARAM, int(1)).await;
    seam.at("ensure_session", 1, Act::Hold);
    // The kernel is built on the real clock: its start-up has timeouts of
    // its own, which a paused clock jumping ahead would fire.
    tokio::time::pause();
    let started = Instant::now();
    let report = pass_at(&seam, &mut capture, 0).await;
    assert_eq!((report.failed, report.lines), (1, 2));
    assert!(
        started.elapsed() >= Duration::from_secs(1) && started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let errors = events(&kernel, CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("took longer than 1000 ms")));
    assert_eq!(
        texts(&kernel, &session(&kernel, "conv-b").await)
            .await
            .len(),
        2
    );
}

/// Prove 18, its first part: a stop during the wait ends the loop at once.
#[tokio::test]
async fn a_stop_during_the_wait_ends_the_loop_at_once() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let (stop, stopped) = watch::channel(false);
    // The loop reads the clock at a pass's start and again at its end,
    // just before its wait: the stop is sent at that second reading.
    let readings = Cell::new(0_u32);
    let clock = || {
        readings.set(readings.get() + 1);
        if readings.get() == 2 {
            stop.send_replace(true);
        }
        Duration::ZERO
    };
    // The kernel is built on the real clock: its start-up has timeouts of
    // its own, which a paused clock jumping ahead would fire.
    tokio::time::pause();
    let started = Instant::now();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &clock).await,
        Ending::Stopped
    );
    assert_eq!(seam.count("switch"), 1, "one pass, and no wait after it");
    assert_eq!(started.elapsed(), Duration::ZERO);
}

/// Prove 18, its second part: a stop during a read ends the pass at the
/// next line with the cursor of the lines written, and the next start
/// writes no row twice.
#[tokio::test]
async fn a_stop_during_a_read_ends_the_pass_at_the_next_line_with_its_cursor() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 4).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 2, Act::Stop(Arc::new(stop)));
    // The kernel is built on the real clock: its start-up has timeouts of
    // its own, which a paused clock jumping ahead would fire.
    tokio::time::pause();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &|| Duration::ZERO).await,
        Ending::Stopped
    );
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await.len(), 2);
    assert_eq!(
        cursor(&kernel, &s).await.offset,
        u64::try_from(steps(0, 2).len()).expect("small")
    );
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    assert_eq!(pass_at(&kernel, &mut restarted, 0).await.lines, 2);
    assert_eq!(
        texts(&kernel, &s).await,
        steps(0, 4).lines().map(str::to_string).collect::<Vec<_>>()
    );
}

/// Prove 18, its third part: a stop while a call never answers: the loop
/// returns inside the bound the test gives it.
#[tokio::test]
async fn a_stop_while_a_call_never_answers_returns_inside_the_bound() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 1, Act::StopAndHold(Arc::new(stop)));
    // The kernel is built on the real clock: its start-up has timeouts of
    // its own, which a paused clock jumping ahead would fire.
    tokio::time::pause();
    let started = Instant::now();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &|| Duration::ZERO).await,
        Ending::Abandoned
    );
    assert!(
        started.elapsed() >= BOUND && started.elapsed() < BOUND + Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        capture.in_flight(),
        Some("conv-a"),
        "what was in flight, for the warn line"
    );
}

/// Step 9 and prove 17 in the loop: passes that fail whole (the switch
/// cannot be read) wait the poll, then twice as long each time, and record
/// nothing.
#[tokio::test]
async fn passes_that_fail_whole_wait_ever_longer_and_record_nothing() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.during("switch", 1, 3, Act::Fail);
    seam.at("switch", 4, Act::Stop(Arc::new(stop)));
    // The kernel is built on the real clock: its start-up has timeouts of
    // its own, which a paused clock jumping ahead would fire.
    tokio::time::pause();
    let started = Instant::now();
    let clock = || started.elapsed();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &clock).await,
        Ending::Stopped
    );
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(5 + 10 + 20) && waited < Duration::from_secs(36),
        "passes at 0, 5, 15 and 35 seconds: {waited:?}"
    );
    assert_eq!(seam.count("switch"), 4);
    assert!(
        events(&kernel, CAPTURE_ERROR).await.is_empty(),
        "nothing recorded"
    );
    assert_eq!(seam.count("message") + seam.count("event"), 0);
}

/// Prove 21, its first part: with the adapter registered, the kernel's boot
/// still returns Ok and the registry still finds it.
#[tokio::test]
async fn with_the_adapter_registered_boot_still_returns_ok() {
    let kernel = kernel().await;
    let root = Root::new();
    let capture = adapter(&kernel, &kernel, &root).await;
    superx_kernel::boot::boot(&kernel).await.expect("boot");
    let found = kernel
        .find_module_by_name(NodeKind::Adapter, ADAPTER_NAME)
        .await
        .expect("lookup");
    assert_eq!(found.as_ref(), Some(capture.entity()));
}

/// Prove 21, its second part: the pid file is written and removed; a pid
/// file naming a process that is not this executable is not a running
/// adapter.
#[tokio::test]
async fn the_pid_file_is_written_and_removed_and_another_process_is_not_the_adapter() {
    let home = Root::new();
    let instance = Instance::read(&home.0).expect("instance");
    let pid = PidFile::write(&instance).await.expect("written");
    let written = std::fs::read_to_string(instance.pid_path()).expect("read");
    assert_eq!(written, std::process::id().to_string());
    let check = instance.clone();
    let live = tokio::task::spawn_blocking(move || daemon::live_pid(&check))
        .await
        .expect("joined");
    assert_eq!(live, None, "this test's own process is not the adapter");
    pid.remove().await;
    assert!(!instance.pid_path().exists());
}
