//! Tests that let time pass: a call or a read cut at its limit, the waits of
//! the loop, a stop and its bounds. They run on tokio's paused clock, on the
//! tests' own database in memory and never on the engine, whose own timers a
//! paused clock would fire: so each wait is exact, and is asserted exactly.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::cell::Cell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use common::gate::Act;
use common::looks::{LetGo, Looks};
use common::rig::{pass_at, try_pass_at, Rig};
use common::*;
use superx_claude_code::capture::Capture;
use superx_claude_code::daemon::PidFile;
use superx_claude_code::going::InFlight;
use superx_claude_code::params::{CALL_SECS_PARAM, PASS_BYTES_PARAM};
use superx_claude_code::rows::CAPTURE_ERROR;
use superx_claude_code::serve::{serve, start_up, Bounds, Ending, StartFiles};
use superx_claude_code::state::Keeper;
use superx_claude_code::Error;
use superx_jeffe::{Call, Kernel};
use tokio::sync::{watch, Notify};
use tokio::time::Instant;

const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The kernel's own limit of a call, and of a connection.
const CALL: Duration = secs(10);
/// The catch-up pause's fallback.
const PAUSE: Duration = Duration::from_millis(100); // skill-allow: §9-duration — a test's expected wait

const BOUNDS: Bounds = Bounds {
    pass: secs(2),
    mark: secs(3),
};

fn no_time() -> Duration {
    Duration::ZERO
}

/// Two conversations of two lines each, and the adapter begun.
async fn two_conversations() -> (Rig, Capture) {
    let rig = Rig::in_memory().await;
    rig.root.write("conv-a", steps(0, 2).as_bytes());
    rig.root.write("conv-b", steps(0, 2).as_bytes());
    let capture = rig.begin().await;
    (rig, capture)
}

/// The loop until it is stopped, its state written in the rig's own folder.
async fn served(
    rig: &Rig,
    capture: &mut Capture,
    stop: watch::Receiver<bool>,
    clock: &dyn Fn() -> Duration,
) -> Ending {
    let zero = DateTime::<Utc>::UNIX_EPOCH;
    let mut keeper = Keeper::new(rig.root.0.join("state.json"), zero);
    serve(capture, &mut keeper, stop, BOUNDS, clock).await
}

/// Each call of a pass, held in its turn: cut at the kernel's limit, it ends
/// the pass, so a database that does not answer costs one limit and not one
/// for each transcript. Afterwards each line is there once.
#[tokio::test(start_paused = true)]
async fn a_call_that_never_answers_costs_a_pass_one_time_limit_and_loses_nothing() {
    for (call, nth) in [
        (Call::Values, 1),
        (Call::Write, 1), // the sessions
        (Call::Positions, 1),
        (Call::Positions, 2),
        (Call::Write, 2), // the lines of conv-a
        (Call::Write, 3), // the lines of conv-b
    ] {
        for act in [Act::Hold, Act::HoldAnswer] {
            costs_one_limit_and_loses_nothing(call, nth, act).await;
        }
    }
}

async fn costs_one_limit_and_loses_nothing(call: Call, nth: usize, act: Act) {
    let (rig, mut capture) = two_conversations().await;
    rig.gate.at(call, nth, act);
    let started = Instant::now();
    let passed = try_pass_at(&mut capture, 0).await;
    assert_eq!(started.elapsed(), CALL, "{call} {nth}");
    assert_eq!(passed.is_err(), call == Call::Values, "{call} {nth}");
    for t in [5, 10] {
        pass_at(&mut capture, t).await;
    }
    for conversation in ["conv-a", "conv-b"] {
        let texts = rig.texts(conversation).await;
        assert_eq!(texts, lines_of(&steps(0, 2)), "{call} {nth}");
    }
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0, "{call} {nth}");
}

/// A new connection that never comes fails its pass whole, at the limit.
#[tokio::test(start_paused = true)]
async fn a_new_connection_that_never_comes_fails_its_pass_whole() {
    let (rig, mut capture) = two_conversations().await;
    rig.gate.next(Call::Values, [Act::Lose]);
    try_pass_at(&mut capture, 0).await.expect_err("whole");
    rig.gate.next(Call::Connect, [Act::Hold]);
    let started = Instant::now();
    try_pass_at(&mut capture, 5).await.expect_err("whole");
    assert_eq!(started.elapsed(), CALL);
    assert_eq!(pass_at(&mut capture, 15).await.lines, 4);
}

/// Each call of the start, failing and never answering, is an error of the
/// start, at the kernel's limit at most, but the kernel's own record of
/// registrations, which stops nothing; the registry is told when the
/// adapter's entity is known, and no pid file is written.
#[tokio::test(start_paused = true)]
async fn each_call_of_the_start_that_fails_or_never_answers_is_an_error_of_the_start() {
    let calls = {
        let rig = Rig::in_memory().await;
        let kernel = rig.connected().await;
        rig.gate.made(); // reading the types there are, as it connects
        assert!(started(&rig, &kernel).await.is_ok());
        rig.gate.made()
    };
    let known = calls
        .iter()
        .position(|c| *c == Call::Ledger)
        .expect("registered");
    for (nth, call) in calls.into_iter().enumerate() {
        for (act, waited) in [(Act::Refuse, Duration::ZERO), (Act::Hold, CALL)] {
            let rig = Rig::in_memory().await;
            let kernel = rig.connected().await;
            rig.gate.at_any(nth + 1, act);
            let began = Instant::now();
            let started = started(&rig, &kernel).await;
            assert_eq!(began.elapsed(), waited, "{call} {nth}");
            // The kernel's record of starts, not kept, stops no start.
            let stops_none = matches!(call, Call::ModuleRecord | Call::Ledger);
            assert_eq!(started.is_ok(), stops_none, "{call} {nth}");
            let pid_file = rig.root.0.join("adapter.pid");
            assert_eq!(pid_file.exists(), stops_none, "{call} {nth}");
            let told = rig.states().await.last().is_some_and(|s| s == "failed");
            assert_eq!(told, nth > known, "{call} {nth}");
        }
    }
}

async fn started(rig: &Rig, kernel: &Kernel) -> Result<(), Error> {
    let pid = PidFile::at(rig.root.0.join("adapter.pid"));
    let (_never, mut stop) = watch::channel(false);
    let files = StartFiles {
        pid: &pid,
        carry: &rig.root.0.join("carry.json"),
    };
    let begun = start_up(kernel, files, &mut stop, &no_time).await?;
    assert!(begun.is_some(), "no stop came");
    Ok(())
}

/// A stop while it starts ends it there, and the registry is told when its
/// entity is known.
#[tokio::test(start_paused = true)]
async fn a_stop_while_it_starts_ends_it_there() {
    let rig = Rig::in_memory().await;
    let kernel = rig.connected().await;
    let pid = PidFile::at(rig.root.0.join("adapter.pid"));
    let (stop, mut stopped) = watch::channel(false);
    rig.gate.next(Call::CursorType, [Act::Stop(stop)]);
    let files = StartFiles {
        pid: &pid,
        carry: &rig.root.0.join("carry.json"),
    };
    let begun = start_up(&kernel, files, &mut stopped, &no_time).await;
    assert!(begun.expect("no failure").is_none());
    assert_eq!(rig.states().await, ["enabled", "starting", "disabled"]);
    assert!(!rig.root.0.join("adapter.pid").exists());
}

/// A pipe nobody writes to in the place of a file: a read of it never
/// ends. Opened for writing and closed when dropped, so that the thread which
/// waits on it goes on.
struct Pipe(PathBuf);

impl Pipe {
    fn put_at(path: &Path) {
        std::fs::remove_file(path).expect("the file is there");
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.expect("mkfifo runs").success());
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let opened = std::fs::OpenOptions::new().write(true).open(&self.0);
        assert!(opened.is_ok() || std::thread::panicking(), "{opened:?}");
    }
}

/// At the `nth` write, the one before it is read, the file at `path`, whose
/// size was looked at before, becomes a pipe: what is told then, and its guard.
/// The first write is of the new sessions, then one of each transcript's lines.
fn becomes_a_pipe(rig: &Rig, nth: usize, path: PathBuf) -> (Arc<Notify>, Pipe) {
    let (told, at) = (Arc::new(Notify::new()), path.clone());
    let tell = Arc::clone(&told);
    let first = move || {
        Pipe::put_at(&at);
        tell.notify_one();
    };
    rig.gate.at(Call::Write, nth, Act::First(Arc::new(first)));
    (told, Pipe(path))
}

/// `step`, the clock moved on by hand, by `limit` and no more, once `told`: a
/// thread that waits on a file keeps the paused clock from moving by itself.
async fn with_time_passing<T>(told: &Notify, limit: Duration, step: impl Future<Output = T>) -> T {
    let passing = async {
        told.notified().await;
        for _ in 0..10 {
            tokio::task::yield_now().await; // the step sets its timer first
        }
        for _ in 0..limit.as_millis() / PAUSE.as_millis() {
            tokio::time::advance(PAUSE).await;
        }
    };
    tokio::join!(step, passing).0
}

/// A read of a file that never ends is cut at its own limit: that transcript
/// has failed and is recorded, and the others are captured.
#[tokio::test(start_paused = true)]
async fn a_read_that_never_ends_is_cut_at_its_limit_and_holds_no_other() {
    let (rig, mut capture) = two_conversations().await;
    rig.root.write("conv-c", steps(0, 2).as_bytes());
    rig.set(&capture, CALL_SECS_PARAM, int(1)).await;
    let (told, _pipe) = becomes_a_pipe(&rig, 2, rig.root.transcript("conv-b"));
    let report = with_time_passing(&told, secs(1), pass_at(&mut capture, 0)).await;
    assert_eq!((report.failed, report.lines), (1, 4));
    let errors = rig.events(CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("took longer than 1000 ms")));
}

/// The same of a side file: it has failed, and the one after it is captured.
#[tokio::test(start_paused = true)]
async fn a_side_files_read_that_never_ends_is_cut_at_its_limit_and_holds_no_other() {
    let (rig, mut capture) = two_conversations().await;
    for name in ["a.md", "b.md"] {
        put(&rig.root.memory(name), b"made-up");
    }
    rig.set(&capture, CALL_SECS_PARAM, int(1)).await;
    let (told, _pipe) = becomes_a_pipe(&rig, 3, rig.root.memory("a.md"));
    let report = with_time_passing(&told, secs(1), pass_at(&mut capture, 0)).await;
    let counts = (report.failed, report.side_files, report.lines);
    assert_eq!(counts, (1, 1, 4));
    let errors = rig.events(CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains("took longer than 1000 ms")));
}

/// A stop while a read never ends: the pass is given its bound, abandoned, and
/// the registry told.
#[tokio::test(start_paused = true)]
async fn a_stop_while_a_read_never_ends_returns_inside_the_bound() {
    let (rig, mut capture) = two_conversations().await;
    let (told, _pipe) = becomes_a_pipe(&rig, 2, rig.root.transcript("conv-b"));
    let (stop, stopped) = watch::channel(false);
    let started = Instant::now();
    let serving = async {
        let ending = served(&rig, &mut capture, stopped, &no_time).await;
        (ending, started.elapsed())
    };
    let asked = Notify::new();
    let stopping = async {
        told.notified().await;
        stop.send_replace(true);
        asked.notify_one();
    };
    let served = with_time_passing(&asked, BOUNDS.pass, serving);
    let ((ending, after), ()) = tokio::join!(served, stopping);
    assert_eq!((ending, after), (Ending::Abandoned, BOUNDS.pass));
    assert_eq!(rig.states().await, ["enabled", "starting", "disabled"]);
}

/// The same two conversations, each in a project of its own, and the adapter's
/// files looked at through a seam that a test holds.
async fn two_projects() -> (Rig, Capture, Looks) {
    let rig = Rig::in_memory().await;
    for (project, session) in [("p", "conv-a"), ("q", "conv-b")] {
        let path = rig.root.0.join(project).join(format!("{session}.jsonl"));
        put(&path, steps(0, 2).as_bytes());
    }
    let looks = Looks::default();
    let capture = rig.begin().await.over(Arc::new(looks.clone()));
    (rig, capture, looks)
}

/// A folder's listing, and a look at a file, that never ends is cut at its
/// limit; it waits, the others are captured, and nothing is concluded from
/// what was not seen. Let through again, it is captured.
#[tokio::test(start_paused = true)]
async fn a_listing_or_a_look_that_never_ends_is_cut_at_its_limit_and_holds_no_other() {
    for held in ["p", "p/conv-a.jsonl"] {
        let (rig, mut capture, looks) = two_projects().await;
        let _let_go = LetGo(looks.clone());
        rig.set(&capture, CALL_SECS_PARAM, int(1)).await;
        looks.holds_at(&rig.root.0.join(held));
        let passing = pass_at(&mut capture, 0);
        let report = with_time_passing(&looks.holds, secs(1), passing).await;
        assert_eq!((report.failed, report.lines), (1, 2), "{held}");
        assert_eq!(rig.texts("conv-b").await.len(), 2);
        looks.forget();
        looks.asked();
        assert_eq!(pass_at(&mut capture, 1).await.lines, 0, "{held}: it waits");
        let asked = looks.asked();
        assert!(!asked.contains(&rig.root.0.join(held)), "{held}: not asked");
        assert_eq!(pass_at(&mut capture, 2).await.lines, 2, "{held}");
        assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 2)));
    }
}

/// A stop while a listing never ends: the pass is given its bound, abandoned,
/// and the registry told.
#[tokio::test(start_paused = true)]
async fn a_stop_while_a_listing_never_ends_returns_inside_the_bound() {
    let (rig, mut capture, looks) = two_projects().await;
    let _let_go = LetGo(looks.clone());
    looks.holds_at(&rig.root.0.join("p"));
    let (stop, stopped) = watch::channel(false);
    let (started, asked) = (Instant::now(), Notify::new());
    let serving = async {
        let mut keeper = Keeper::new(rig.root.0.join("no/state.json"), DateTime::UNIX_EPOCH);
        let ending = serve(&mut capture, &mut keeper, stopped, BOUNDS, &no_time).await;
        (ending, started.elapsed())
    };
    let stopping = async {
        looks.holds.notified().await;
        stop.send_replace(true);
        asked.notify_one();
    };
    let served = with_time_passing(&asked, BOUNDS.pass, serving);
    let ((ending, after), ()) = tokio::join!(served, stopping);
    assert_eq!((ending, after), (Ending::Abandoned, BOUNDS.pass));
    assert_eq!(rig.states().await, ["enabled", "starting", "disabled"]);
    assert_eq!(capture.in_flight(), Some(&InFlight::Listing));
}

/// A stop during the wait ends the loop at once.
#[tokio::test(start_paused = true)]
async fn a_stop_during_the_wait_ends_the_loop_at_once() {
    let (rig, mut capture) = two_conversations().await;
    let (stop, stopped) = watch::channel(false);
    // The loop reads the clock at a pass's start and again at its end, before
    // its wait: the stop is sent at that second reading.
    let readings = Cell::new(0_u32);
    let clock = || {
        readings.set(readings.get() + 1);
        if readings.get() == 2 {
            stop.send_replace(true);
        }
        Duration::ZERO
    };
    let started = Instant::now();
    let ending = served(&rig, &mut capture, stopped, &clock).await;
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(started.elapsed(), Duration::ZERO);
    let values = rig.gate.made().into_iter().filter(|c| *c == Call::Values);
    assert_eq!(values.count(), 1, "one pass, and no wait after it");
    assert_eq!(rig.states().await, ["enabled", "starting", "disabled"]);
}

/// A stop in the middle of the work ends the pass with the write in flight:
/// no call is begun after it but the mark, the batch being filled is let go,
/// and the next start has each line once.
#[tokio::test(start_paused = true)]
async fn a_stop_in_the_middle_begins_no_call_but_the_mark_and_repeats_nothing() {
    for (call, nth) in [
        (Call::Values, 1),
        (Call::Write, 1),
        (Call::Positions, 1),
        (Call::Write, 2),
        (Call::Write, 3),
    ] {
        let (rig, mut capture) = two_conversations().await;
        let (stop, stopped) = watch::channel(false);
        rig.gate.at(call, nth, Act::Stop(stop));
        let ending = served(&rig, &mut capture, stopped, &no_time).await;
        assert_eq!(ending, Ending::Stopped, "{call} {nth}");
        let made = rig.gate.made();
        let of_its_kind = made.iter().enumerate().filter(|(_, c)| **c == call);
        let at = of_its_kind.map(|(i, _)| i).nth(nth - 1).expect("made");
        assert_eq!(made[at + 1..], [Call::Write], "{call} {nth}: the mark");
        let mut restarted = rig.begin().await;
        pass_at(&mut restarted, 0).await;
        for conversation in ["conv-a", "conv-b"] {
            let texts = rig.texts(conversation).await;
            assert_eq!(texts, lines_of(&steps(0, 2)), "{call} {nth}");
        }
    }
}

/// A stop between two lines of a batch being filled writes nothing of it.
#[tokio::test(start_paused = true)]
async fn a_stop_between_two_lines_lets_the_batch_being_filled_go() {
    let (rig, mut capture) = two_conversations().await;
    pass_at(&mut capture, 0).await;
    let a = rig.root.transcript("conv-a");
    append(&a, steps(2, 50).as_bytes());
    rig.gate.made();
    let (stop, stopped) = watch::channel(false);
    let passing = capture.pass(secs(5), &stopped);
    tokio::pin!(passing);
    // The pass is asked on until it filled some lines of its batch: it gives
    // way after each.
    let mut ways = 0_u32;
    let report = std::future::poll_fn(|cx| {
        let polled = passing.as_mut().poll(cx);
        if rig.gate.has_made(Call::Values) {
            ways += 1;
        }
        if ways == 20 {
            stop.send_replace(true);
        }
        polled
    });
    let report = report.await.expect("the pass");
    assert_eq!((report.read, report.lines, report.batches), (1, 0, 0));
    assert_eq!(rig.gate.made(), [Call::Values], "nothing written");
    assert_eq!(pass_at(&mut rig.begin().await, 0).await.lines, 50);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 52)));
}

/// A stop while a call never answers: the pass is given its bound and
/// abandoned, and what was in flight is known.
#[tokio::test(start_paused = true)]
async fn a_stop_while_a_call_never_answers_returns_inside_the_bound() {
    let (rig, mut capture) = two_conversations().await;
    let (stop, stopped) = watch::channel(false);
    rig.gate.at(Call::Write, 2, Act::StopAndHold(stop));
    let started = Instant::now();
    let ending = served(&rig, &mut capture, stopped, &no_time).await;
    assert_eq!(ending, Ending::Abandoned);
    assert_eq!(started.elapsed(), BOUNDS.pass);
    let Some(InFlight::Transcript(place)) = capture.in_flight() else {
        panic!("a transcript was in flight: {:?}", capture.in_flight());
    };
    assert_eq!(place.owner.session(), Some("conv-a"));
    assert_eq!(
        rig.states().await,
        ["enabled", "starting", "disabled"],
        "told all the same"
    );
}

/// With every call held from the stop on, the pass is abandoned at its bound,
/// the mark is given up at its own, and the loop returns at their sum.
#[tokio::test(start_paused = true)]
async fn with_every_call_held_from_the_stop_on_stopping_takes_the_sum_of_its_bounds() {
    let (rig, mut capture) = two_conversations().await;
    let (stop, stopped) = watch::channel(false);
    rig.gate.at(Call::Write, 2, Act::StopAndHoldAll(stop));
    let started = Instant::now();
    let ending = served(&rig, &mut capture, stopped, &no_time).await;
    assert_eq!(ending, Ending::Abandoned);
    assert_eq!(started.elapsed(), BOUNDS.pass + BOUNDS.mark);
    assert_eq!(rig.gate.made().last(), Some(&Call::Write), "asked once");
    assert_eq!(
        rig.states().await,
        ["enabled", "starting"],
        "and never answered"
    );
}

/// Passes that fail whole wait the poll, then twice as long each time, and
/// record nothing.
#[tokio::test(start_paused = true)]
async fn passes_that_fail_whole_wait_ever_longer_and_record_nothing() {
    let (rig, mut capture) = two_conversations().await;
    let (stop, stopped) = watch::channel(false);
    rig.gate.next(
        Call::Values,
        [Act::Refuse, Act::Refuse, Act::Refuse, Act::Stop(stop)],
    );
    let rows = rig.counts().await;
    let (events, others) = (rows[1], [rows[0], rows[2], rows[3]]);
    let started = Instant::now();
    let clock = || started.elapsed();
    let ending = served(&rig, &mut capture, stopped, &clock).await;
    assert_eq!(ending, Ending::Stopped);
    assert_eq!(started.elapsed(), secs(2 + 4 + 8), "at 0, 2, 6 and 14 s");
    let rows = rig.counts().await;
    assert_eq!([rows[0], rows[2], rows[3]], others);
    assert_eq!(
        rows[1],
        events + 1,
        "the mark that it stopped, and no other"
    );
}

/// While a transcript has bytes unread the passes are the catch-up pause
/// apart; once nothing is left, the poll.
#[tokio::test(start_paused = true)]
async fn catching_up_pauses_between_reads_and_then_waits_the_poll() {
    let rig = Rig::in_memory().await;
    rig.root.write("conv-a", steps(0, 4).as_bytes());
    let mut capture = rig.begin().await;
    let line = i64::try_from(steps(0, 1).len()).expect("small");
    rig.set(&capture, PASS_BYTES_PARAM, int(line)).await;
    let (stop, stopped) = watch::channel(false);
    rig.gate.at(Call::Values, 5, Act::Stop(stop));
    let started = Instant::now();
    served(&rig, &mut capture, stopped, &no_time).await;
    assert_eq!(
        started.elapsed(),
        PAUSE * 3 + secs(2),
        "a line a pass, three pauses, then the poll"
    );
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 4)));
}
