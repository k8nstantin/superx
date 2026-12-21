//! Tests of the loop, the registry and the pid file (spec step 14). The
//! tests that let time pass run on tokio's paused clock against the tests'
//! own store in memory, which holds no engine: there the waits are exact.
//! The two tests against the in-memory engine never pause the clock. Each
//! test names the prove of the spec it is.
#![cfg(test)]

mod common;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use common::memory::Memory;
use common::*;
use superx_adapter_antigravity::daemon::{self, PidFile};
use superx_adapter_antigravity::follow::{saved, CAPTURE_ERROR};
use superx_adapter_antigravity::instance::Instance;
use superx_adapter_antigravity::params::CALL_SECS_PARAM;
use superx_adapter_antigravity::serve::{serve, serve_then_stopped, Bounds, Ending};
use superx_adapter_antigravity::ADAPTER_NAME;
use superx_kernel::NodeKind;
use tokio::sync::watch;
use tokio::time::Instant;

const BOUND: Duration = Duration::from_secs(2);

/// Prove 14: a call that never answers is cut at the time limit: that
/// transcript has failed, the other is captured, and the pass returns.
#[tokio::test(start_paused = true)]
async fn a_call_that_never_answers_is_cut_at_the_time_limit() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
    memory.set(CALL_SECS_PARAM, int(1));
    seam.at("ensure_session", 1, Act::Hold);
    let started = Instant::now();
    let report = pass_at(&seam, &mut capture, 0).await;
    assert_eq!((report.failed, report.lines), (1, 2));
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    let errors = memory.events(CAPTURE_ERROR);
    assert_eq!(errors.len(), 1);
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("took longer than 1000 ms")));
    assert_eq!(memory.texts("conv-b").len(), 2);
}

/// Prove 18, its first part: a stop during the wait ends the loop at once.
#[tokio::test(start_paused = true)]
async fn a_stop_during_the_wait_ends_the_loop_at_once() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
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
#[tokio::test(start_paused = true)]
async fn a_stop_during_a_read_ends_the_pass_at_the_next_line_with_its_cursor() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 4).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 2, Act::Stop(Arc::new(stop)));
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &|| Duration::ZERO).await,
        Ending::Stopped
    );
    assert_eq!(memory.texts("conv-a").len(), 2);
    let cursor = memory.newest_cursor("conv-a").expect("a cursor");
    assert_eq!(
        saved(&cursor).expect("the adapter's cursor").offset,
        u64::try_from(steps(0, 2).len()).expect("small")
    );
    let mut restarted = adapter_in_memory(&memory, &memory, &root).await;
    assert_eq!(pass_at(&memory, &mut restarted, 0).await.lines, 2);
    assert_eq!(
        memory.texts("conv-a"),
        steps(0, 4).lines().map(str::to_string).collect::<Vec<_>>()
    );
}

/// Prove 18, its third part: a stop while a call never answers: the loop
/// returns at the bound the test gives it.
#[tokio::test(start_paused = true)]
async fn a_stop_while_a_call_never_answers_returns_at_the_bound() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 1, Act::StopAndHold(Arc::new(stop)));
    let started = Instant::now();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &|| Duration::ZERO).await,
        Ending::Abandoned
    );
    assert_eq!(started.elapsed(), BOUND);
    assert_eq!(
        capture.in_flight(),
        Some("conv-a"),
        "what was in flight, for the warn line"
    );
}

/// Prove 25: with every call held from the stop on, the pass is abandoned
/// at its bound, `mark_disabled` is given up at its own, and what `run`
/// ends by returns no later than their sum.
#[tokio::test(start_paused = true)]
async fn stopping_ends_at_the_sum_of_its_bounds_whatever_the_calls_do() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 1, Act::StopAndHold(Arc::new(stop)));
    seam.at("mark_disabled", 1, Act::Hold);
    let bounds = Bounds {
        pass: BOUND,
        registry: Duration::from_secs(1),
    };
    let started = Instant::now();
    assert_eq!(
        serve_then_stopped(&mut capture, &seam, stopped, bounds, &|| Duration::ZERO).await,
        Ending::Abandoned
    );
    assert_eq!(started.elapsed(), BOUND + Duration::from_secs(1));
    assert_eq!(seam.count("mark_disabled"), 1, "tried once, then given up");
    assert_eq!(memory.disabled(), 0);
}

/// Step 9 and prove 17 in the loop: passes that fail whole (the switch
/// cannot be read) wait the poll, then twice as long each time, and record
/// nothing.
#[tokio::test(start_paused = true)]
async fn passes_that_fail_whole_wait_ever_longer_and_record_nothing() {
    let memory = Memory::new();
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&memory);
    let mut capture = adapter_in_memory(&seam, &memory, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.during("switch", 1, 3, Act::Fail);
    seam.at("switch", 4, Act::Stop(Arc::new(stop)));
    let started = Instant::now();
    let clock = || started.elapsed();
    assert_eq!(
        serve(&mut capture, &seam, stopped, BOUND, &clock).await,
        Ending::Stopped
    );
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(5 + 10 + 20),
        "passes at 0, 5, 15 and 35 seconds"
    );
    assert_eq!(seam.count("switch"), 4);
    assert!(memory.events(CAPTURE_ERROR).is_empty(), "nothing recorded");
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
