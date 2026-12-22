//! Tests that let time pass (spec step 14, proves 14, 18 and 25): a call
//! cut at its limit, the waits of the loop, a stop and its bounds. They run
//! on tokio's paused clock, against the tests' own store in memory and
//! never against the engine, whose own timers a paused clock would fire: so
//! each wait is exact, and is asserted exactly.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use common::mem::Mem;
use common::*;
use superx_adapter_antigravity::capture::{Capture, InFlight, CAPTURE_ERROR};
use superx_adapter_antigravity::params::{CALL_SECS_PARAM, PASS_BYTES_PARAM, ROOT_PARAM};
use superx_adapter_antigravity::serve::{serve, Bounds, Ending};
use tokio::sync::watch;
use tokio::time::Instant;

const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The catch-up pause's fallback.
const PAUSE: Duration = Duration::from_millis(100); // skill-allow: §9-duration — a test's expected wait

const BOUNDS: Bounds = Bounds {
    pass: secs(2),
    mark: secs(3),
};

/// The adapter begun through `seam`, `root` its Antigravity root.
async fn begun(seam: &Seam<'_>, mem: &Mem, root: &Root) -> Capture {
    mem.set(ROOT_PARAM, string(&root.0.to_string_lossy()));
    Capture::begin(seam).await.expect("begun")
}

fn no_time() -> Duration {
    Duration::ZERO
}

/// Prove 14: a call that never answers is cut at the time limit: that
/// transcript has failed, the other is captured, and the pass returns.
#[tokio::test(start_paused = true)]
async fn a_call_that_never_answers_is_cut_at_the_time_limit() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    mem.set(CALL_SECS_PARAM, int(1));
    seam.at("ensure_session", 1, Act::Hold);
    let started = Instant::now();
    let report = pass_at(&seam, &mut capture, 0).await;
    assert_eq!(started.elapsed(), secs(1), "one call, cut at its limit");
    assert_eq!((report.failed, report.lines), (1, 2));
    let errors = mem.events(CAPTURE_ERROR);
    assert_eq!(errors.len(), 1);
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("took longer than 1000 ms")));
    assert_eq!(mem.texts("conv-b").len(), 2);
}

/// Prove 14, for every other call of a try: each held in its turn, the
/// try is cut at the limit and the other transcript is captured.
#[tokio::test(start_paused = true)]
async fn each_call_of_a_try_that_never_answers_is_cut_and_holds_no_other_transcript() {
    for call in ["latest_cursor", "message", "cursor"] {
        let (mem, root) = (Mem::new(), Root::new());
        root.write("conv-a", steps(0, 2).as_bytes());
        root.write("conv-b", steps(0, 2).as_bytes());
        let seam = Seam::new(&mem);
        let mut capture = begun(&seam, &mem, &root).await;
        mem.set(CALL_SECS_PARAM, int(1));
        seam.at(call, 1, Act::Hold);
        let started = Instant::now();
        let report = pass_at(&seam, &mut capture, 0).await;
        assert_eq!((report.failed, started.elapsed()), (1, secs(1)), "{call}");
        assert_eq!(mem.texts("conv-b"), lines_of(&steps(0, 2)), "{call}");
        pass_at(&seam, &mut capture, 5).await;
        assert_eq!(mem.texts("conv-a"), lines_of(&steps(0, 2)), "{call}");
    }
}

/// Step 9: each call made once as `run` starts, failing and never
/// answering, is an error of the start, at the limit's fallback at most.
#[tokio::test(start_paused = true)]
async fn each_call_of_the_start_that_fails_or_never_answers_is_an_error_of_the_start() {
    for call in [
        "register",
        "mark_starting",
        "ensure_agent",
        "ensure_cursor_type",
    ] {
        for (act, waited) in [(Act::Fail, 0), (Act::Hold, 120)] {
            let mem = Mem::new();
            let seam = Seam::new(&mem);
            seam.at(call, 1, act);
            let started = Instant::now();
            assert!(Capture::begin(&seam).await.is_err(), "{call}");
            assert_eq!(started.elapsed(), secs(waited), "{call}");
        }
    }
}

/// Step 9: a pass whose parameters or switch cannot be read, or never
/// answer, fails whole and writes nothing: never a pass that found nothing.
#[tokio::test(start_paused = true)]
async fn a_pass_whose_settings_cannot_be_read_fails_whole_and_writes_nothing() {
    for call in ["parameter", "switch"] {
        for act in [Act::Fail, Act::Hold] {
            let (mem, root) = (Mem::new(), Root::new());
            root.write("conv-a", steps(0, 2).as_bytes());
            let seam = Seam::new(&mem);
            let mut capture = begun(&seam, &mem, &root).await;
            seam.at(call, 1, act);
            let (_never, stop) = watch::channel(false);
            let passed = capture.pass(&seam, Duration::ZERO, &stop).await;
            assert!(passed.is_err(), "{call}");
            assert_eq!(seam.count("ensure_session") + seam.count("event"), 0);
        }
    }
}

/// Step 9: a capture_error that never answers is cut too, and the pass goes
/// on to the next transcript.
#[tokio::test(start_paused = true)]
async fn a_failure_whose_record_never_answers_holds_no_other_transcript() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    mem.set(CALL_SECS_PARAM, int(1));
    seam.at("ensure_session", 1, Act::Fail);
    seam.at("event", 1, Act::Hold);
    let started = Instant::now();
    let report = pass_at(&seam, &mut capture, 0).await;
    assert_eq!(started.elapsed(), secs(1));
    assert_eq!((report.failed, report.lines, report.events), (1, 2, 0));
}

/// Prove 18, its first part: a stop during the wait ends the loop at once.
#[tokio::test(start_paused = true)]
async fn a_stop_during_the_wait_ends_the_loop_at_once() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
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
    let ending = serve(&mut capture, &seam, stopped, BOUNDS, &clock).await;
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(seam.count("switch"), 1, "one pass, and no wait after it");
    assert_eq!(mem.states(), ["starting", "disabled"]);
}

/// Prove 18, its second part: a stop during a read ends the pass at the
/// next line with the cursor of the lines written, and the next start
/// writes no row twice.
#[tokio::test(start_paused = true)]
async fn a_stop_during_a_read_ends_the_pass_at_the_next_line_with_its_cursor() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 4).as_bytes());
    root.write("conv-b", steps(0, 4).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 2, Act::Stop(Arc::new(stop)));
    let ending = serve(&mut capture, &seam, stopped, BOUNDS, &no_time).await;
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(mem.texts("conv-a").len(), 2);
    let two = u64::try_from(steps(0, 2).len()).expect("small");
    assert_eq!(mem.cursor("conv-a").offset, two);
    assert_eq!(
        seam.count("ensure_session"),
        1,
        "no transcript after it is read"
    );
    let mut restarted = Capture::begin(&mem).await.expect("begun again");
    assert_eq!(pass_at(&mem, &mut restarted, 0).await.lines, 2 + 4);
    assert_eq!(mem.texts("conv-a"), lines_of(&steps(0, 4)));
}

/// Prove 18, its third part: a stop while a call never answers: the pass is
/// given its bound and abandoned, and what was in flight is known.
#[tokio::test(start_paused = true)]
async fn a_stop_while_a_call_never_answers_returns_inside_the_bound() {
    let (mem, root) = (Mem::new(), Root::new());
    let file = root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 1, Act::StopAndHold(Arc::new(stop)));
    let started = Instant::now();
    let ending = serve(&mut capture, &seam, stopped, BOUNDS, &no_time).await;
    assert_eq!(ending, Ending::Abandoned);
    assert_eq!(started.elapsed(), BOUNDS.pass);
    let Some(InFlight::Transcript(place)) = capture.in_flight() else {
        panic!("a transcript was in flight: {:?}", capture.in_flight());
    };
    assert_eq!(
        (place.conversation.as_str(), &place.path),
        ("conv-a", &file)
    );
    assert_eq!(
        mem.states(),
        ["starting", "disabled"],
        "the registry is told, the pass abandoned or not"
    );
}

/// Prove 25: with every call held from the stop on, the pass is abandoned
/// at its bound, `mark_disabled` is given up at its own, and the function
/// `run` ends by returns at their sum.
#[tokio::test(start_paused = true)]
async fn with_every_call_held_from_the_stop_on_stopping_takes_the_sum_of_its_bounds() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.at("message", 1, Act::StopAndHoldAll(Arc::new(stop)));
    let started = Instant::now();
    let ending = serve(&mut capture, &seam, stopped, BOUNDS, &no_time).await;
    assert_eq!(ending, Ending::Abandoned);
    assert_eq!(started.elapsed(), BOUNDS.pass + BOUNDS.mark);
    assert_eq!(seam.count("mark_disabled"), 1, "asked once");
    assert_eq!(mem.states(), ["starting"], "and never answered");
}

/// Step 9 and prove 17 in the loop: passes that fail whole (the switch
/// cannot be read) wait the poll, then twice as long each time, and record
/// nothing.
#[tokio::test(start_paused = true)]
async fn passes_that_fail_whole_wait_ever_longer_and_record_nothing() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    let (stop, stopped) = watch::channel(false);
    seam.during("switch", 1, 3, Act::Fail);
    seam.at("switch", 4, Act::Stop(Arc::new(stop)));
    let started = Instant::now();
    let clock = || started.elapsed();
    let ending = serve(&mut capture, &seam, stopped, BOUNDS, &clock).await;
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(
        started.elapsed(),
        secs(5 + 10 + 20),
        "passes at 0, 5, 15 and 35 seconds"
    );
    assert_eq!(seam.count("switch"), 4);
    assert_eq!(
        seam.count("message") + seam.count("event") + seam.count("cursor"),
        0
    );
}

/// Step 10: while a transcript has bytes unread the passes are the catch-up
/// pause apart; once nothing is left, the poll.
#[tokio::test(start_paused = true)]
async fn catching_up_pauses_between_reads_and_then_waits_the_poll() {
    let (mem, root) = (Mem::new(), Root::new());
    root.write("conv-a", steps(0, 4).as_bytes());
    let seam = Seam::new(&mem);
    let mut capture = begun(&seam, &mem, &root).await;
    let line = i64::try_from(steps(0, 1).len()).expect("small");
    mem.set(PASS_BYTES_PARAM, int(line));
    let (stop, stopped) = watch::channel(false);
    seam.at("switch", 5, Act::Stop(Arc::new(stop)));
    let started = Instant::now();
    serve(&mut capture, &seam, stopped, BOUNDS, &no_time).await;
    assert_eq!(
        started.elapsed(),
        PAUSE * 3 + secs(5),
        "a line a pass, three pauses, then the poll"
    );
    assert_eq!(mem.texts("conv-a"), lines_of(&steps(0, 4)));
}
