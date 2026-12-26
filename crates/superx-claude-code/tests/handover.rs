//! The hand-over from the capture inside `superx` to this adapter and back, on
//! one database: the old positions as that capture wrote them, written out
//! here field for field.
#![cfg(test)]

#[path = "handover/carry.rs"]
mod carried;
#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;
#[path = "../examples/handover/steps.rs"]
mod steps;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::DateTime;
use common::rig::{id_of, pass_at, version_of, Rig};
use common::*;
use steps::files::check;
use steps::{give, take, Error, Given, Taken};
use superx_claude_code::capture::Capture;
use superx_claude_code::carry::{self, Carry};
use superx_claude_code::instance::{carry_path, state_path};
use superx_claude_code::names::Names;
use superx_claude_code::params::ROOT_PARAM;
use superx_claude_code::state::Keeper;
use superx_claude_code::{daemon, jsonfile};
use superx_jeffe::value::{Array, Object, RecordId, Value};
use superx_jeffe::Table;

const LIMIT: Duration = Duration::from_secs(5); // skill-allow: §9-duration — a test's own limit
const OFF: &str = "2026-12-25T10:00:02Z  INFO superx_kernel::capture: capture paused by operator";
const ON: &str = "2026-12-25T10:00:01Z  INFO superx_kernel::capture: capture resumed by operator";

fn len(s: &str) -> i64 {
    i64::try_from(s.len()).expect("small")
}

fn object(fields: &[(&str, Value)]) -> Value {
    let of = |(name, value): &(&str, Value)| ((*name).to_string(), value.clone());
    Value::Object(Object::from_iter(fields.iter().map(of)))
}

/// What is in an old position's metadata, `files` by their paths.
fn old_files(files: &[(&Path, Value)]) -> Value {
    let of = |(path, value): &(&Path, Value)| (key(path), value.clone());
    let files = Value::Object(Object::from_iter(files.iter().map(of)));
    object(&[("files", files)])
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A side file's version as the old capture has it.
fn stamp(path: &Path) -> Value {
    let version = version_of(path);
    let bytes = i64::try_from(version.bytes).expect("small");
    Value::Array(Array::from(vec![int(bytes), int(version.modified)]))
}

/// A database with an old kernel and the new one on it, two roots of projects,
/// and an instance's home whose log says the old capture is off.
struct Both {
    rig: Rig,
    old: superx_kernel::Kernel,
    second: Root,
    home: Root,
}

impl Both {
    async fn new() -> Self {
        let rig = Rig::on_the_engine().await;
        let second = Root::new();
        let capture = rig.begin().await;
        let roots = [&rig.root, &second].map(|root| string(&key(&root.0)));
        let roots = Value::Array(Array::from(roots.to_vec()));
        rig.set(&capture, ROOT_PARAM, roots).await;
        let home = Root::new();
        let both = Self {
            old: superx_kernel::Kernel::from_db(rig.db().clone()),
            rig,
            second,
            home,
        };
        both.log("superx.log.2026-12-24", &[ON]);
        both.log(
            "superx.log.2026-12-25",
            &[ON, "another line", OFF, "and one"],
        );
        both.log("surreal.log", &[ON]);
        both
    }

    fn log(&self, name: &str, lines: &[&str]) {
        let path = self.home.0.join("logs").join(name);
        put(&path, format!("{}\n", lines.join("\n")).as_bytes());
    }

    /// A project folder as the old capture knows one.
    async fn source(&self, name: &str, folder: &Path) -> RecordId {
        let made = self.old.create_entity("node_source").await.expect("made");
        let descriptor = object(&[
            ("name", string(name)),
            ("locator", string(&key(folder))),
            ("adapter", string("adapter_claude_code")),
        ]);
        let named = self
            .old
            .supersede_state(made.clone(), "attr_source_descriptor", descriptor)
            .await;
        named.expect("named");
        made
    }

    /// A position of the old capture's.
    async fn old_position(&self, of: &RecordId, cursor_type: &str, metadata: Value) {
        let typed = self
            .old
            .ensure_cursor_type(cursor_type, "telemetry", "")
            .await;
        typed.expect("its type");
        let Value::Object(metadata) = metadata else {
            panic!("an object");
        };
        let events = Some("3".to_string());
        let written = self
            .old
            .write_cursor(of.clone(), cursor_type, events, Some(metadata))
            .await;
        written.expect("written");
    }

    /// What the old capture would go on from.
    async fn newest(&self, of: &RecordId, cursor_type: &str) -> Value {
        let cursor = self.old.latest_cursor(of.clone(), cursor_type).await;
        let cursor = cursor.expect("read").expect("one is there");
        Value::Object(cursor.metadata.expect("its files"))
    }

    /// The adapter started on what is handed over.
    async fn started(&self) -> Capture {
        let kernel = self.rig.connected().await;
        let mut names = Names::begin(&kernel, &mut None).await.expect("begun");
        let path = carry_path(&self.home.0);
        let taken = carry::take(&kernel, &mut names, &path, LIMIT, &|| Duration::ZERO).await;
        taken.expect("taken over");
        assert!(!path.exists());
        Capture::new(kernel, names)
    }

    /// What `status` shows of `capture`, written down.
    async fn written_down(&self, capture: &Capture) {
        let path = state_path(&self.home.0);
        std::fs::create_dir_all(path.parent().expect("its folder")).expect("made");
        let mut keeper = Keeper::new(path, DateTime::UNIX_EPOCH);
        keeper.note_last(capture, Duration::ZERO, LIMIT).await;
    }
}

const TRANSCRIPTS: &str = "claude_code_transcript";
const SIDE_FILES: &str = "claude_code_files";

/// Three transcripts and two side files, captured in part by the old one.
struct Partly {
    both: Both,
    own: PathBuf,
    subagent: PathBuf,
    /// Under the second root.
    far: PathBuf,
    /// Of the same folder, and not on the disk any more.
    gone: PathBuf,
    same: PathBuf,
    changed: PathBuf,
    /// The old capture's entities of the two folders.
    near: RecordId,
    apart: RecordId,
    /// The bytes captured of all transcripts.
    bytes: i64,
}

impl Partly {
    async fn captured() -> Self {
        let both = Both::new().await;
        let root = &both.rig.root;
        let own = root.write(S1, format!("{} \n{}", steps(0, 3), steps(3, 2)).as_bytes());
        let subagent = root.subagent(S1, "agent-1");
        put(&subagent, steps(10, 4).as_bytes());
        let far = both.second.write(S2, steps(20, 4).as_bytes());
        let gone = both.second.transcript(S3);
        let (same, changed) = (root.side(S1, "a.txt"), root.memory("b.md"));
        put(&same, b"saved");
        put(&changed, b"early");

        let near = both.source("claude_code/p", &root.project()).await;
        let named = format!("claude_code/{}", key(&both.second.project()));
        let apart = both.source(&named, &both.second.project()).await;
        let first = old_files(&[(&own, int(len(&steps(0, 1)))), (&subagent, int(0))]);
        both.old_position(&near, TRANSCRIPTS, first).await;
        let ends = [
            len(&steps(0, 3)) + 2,
            len(&steps(10, 1)),
            len(&steps(20, 2)),
            70,
        ];
        let newer = old_files(&[(&own, int(ends[0])), (&subagent, int(ends[1]))]);
        both.old_position(&near, TRANSCRIPTS, newer).await;
        let other = old_files(&[(&far, int(ends[2])), (&gone, int(ends[3]))]);
        both.old_position(&apart, TRANSCRIPTS, other).await;
        let versions = old_files(&[(&same, stamp(&same)), (&changed, stamp(&changed))]);
        both.old_position(&near, SIDE_FILES, versions).await;
        put(&changed, b"changed since");
        Self {
            both,
            own,
            subagent,
            far,
            gone,
            same,
            changed,
            near,
            apart,
            bytes: ends.iter().sum(),
        }
    }

    /// The adapter goes on behind what was handed over, and `check` bears it
    /// out.
    async fn captured_on(&self) -> Capture {
        let (both, rig) = (&self.both, &self.both.rig);
        let mut capture = both.started().await;
        let report = pass_at(&mut capture, 0).await;
        assert_eq!((report.lines, report.side_files), (2 + 3 + 2, 1));
        let of_s1 = lines_of(&format!("{}{}", steps(3, 2), steps(11, 3)));
        assert_eq!(rig.texts(S1).await, of_s1);
        assert_eq!(rig.texts(S2).await, lines_of(&steps(22, 2)));
        both.written_down(&capture).await;
        let checked = check(&both.home.0).await.expect("checked");
        assert_eq!((checked.transcripts, checked.wrong.len()), (3, 0));
        assert_eq!((checked.lines, checked.unread_bytes), (5 + 4 + 4, 0));
        capture
    }

    /// The old capture's newest positions name each file at its end.
    async fn given_back(&self) {
        let both = &self.both;
        let offsets = old_files(&[
            (&self.own, size(&self.own)),
            (&self.subagent, size(&self.subagent)),
        ]);
        assert_eq!(both.newest(&self.near, TRANSCRIPTS).await, offsets);
        let versions = old_files(&[
            (&self.same, stamp(&self.same)),
            (&self.changed, stamp(&self.changed)),
        ]);
        assert_eq!(both.newest(&self.near, SIDE_FILES).await, versions);
        let offsets = old_files(&[(&self.far, size(&self.far)), (&self.gone, int(70))]);
        assert_eq!(both.newest(&self.apart, TRANSCRIPTS).await, offsets);
    }
}

fn size(path: &Path) -> Value {
    int(i64::try_from(version_of(path).bytes).expect("small"))
}

/// Handed over, captured on, and handed back: nothing is captured twice and
/// nothing is left out.
#[tokio::test]
async fn taken_over_captured_on_and_given_back_each_goes_on_behind_the_other() {
    let partly = Partly::captured().await;
    let both = &partly.both;
    let taken = take(&both.old, &both.home.0).await.expect("taken");
    let wanted = Taken {
        transcripts: 4,
        gone: 1,
        bytes: u64::try_from(partly.bytes).expect("small"),
        lines: 3 + 1 + 2,
        side_files: 2,
    };
    assert_eq!(taken, wanted);
    let mut capture = partly.captured_on().await;
    // A project the old capture never saw.
    let new = both.rig.root.0.join("new").join(format!("{S3}.jsonl"));
    put(&new, steps(30, 2).as_bytes());
    pass_at(&mut capture, 5).await;
    let given = give(&both.old, &both.home.0).await.expect("given");
    let wanted = Given {
        transcripts: 5,
        side_files: 2,
        folders: 3,
        new_folders: 1,
        of_no_folder: 0,
    };
    assert_eq!(given, wanted);
    partly.given_back().await;
    let folder = new.parent().expect("its folder");
    let made = its_source_is_as_the_old_capture_makes_it(&both.rig, folder).await;
    let offsets = old_files(&[(&new, size(&new))]);
    assert_eq!(both.newest(&made, TRANSCRIPTS).await, offsets);
}

/// Handed back, the old one captures on; handed over again, the new one goes on
/// behind that, whatever it had itself.
#[tokio::test]
async fn handed_over_a_second_time_it_goes_on_behind_what_the_old_one_did_meanwhile() {
    let partly = Partly::captured().await;
    let (both, far) = (&partly.both, &partly.far);
    take(&both.old, &both.home.0).await.expect("taken");
    partly.captured_on().await;
    give(&both.old, &both.home.0).await.expect("given");
    append(far, steps(24, 3).as_bytes());
    let offsets = old_files(&[(far, int(len(&steps(20, 6)))), (&partly.gone, int(70))]);
    both.old_position(&partly.apart, TRANSCRIPTS, offsets).await;
    let taken = take(&both.old, &both.home.0).await.expect("taken");
    assert_eq!((taken.transcripts, taken.lines), (4, 5 + 4 + 6));
    let report = pass_at(&mut both.started().await, 0).await;
    assert_eq!((report.lines, report.side_files), (1, 0));
    let of_s2 = lines_of(&format!("{}{}", steps(22, 2), steps(26, 1)));
    assert_eq!(both.rig.texts(S2).await, of_s2);
}

/// The folder `at`, new to the old capture: one entity with its descriptor, and
/// the event of it, field for field.
async fn its_source_is_as_the_old_capture_makes_it(rig: &Rig, at: &Path) -> RecordId {
    let descriptor = object(&[
        ("name", string("claude_code/new")),
        ("locator", string(&key(at))),
        ("adapter", string("adapter_claude_code")),
    ]);
    let ledger = rig.rows(Table::StateLedger).await;
    let is_it = |row: &&Object| row.get("payload") == Some(&descriptor);
    let of_it: Vec<&Object> = ledger.iter().filter(is_it).collect();
    let [one] = of_it[..] else {
        panic!("one source: {of_it:?}");
    };
    let source = id_of(one, "target");
    let mut events = rig.rows(Table::TelemetryStream).await;
    events.retain(|e| text_of(e, "lifecycle_event").as_deref() == Some("source_discovered"));
    let [event] = &events[..] else {
        panic!("one event: {events:?}");
    };
    assert_eq!(id_of(event, "subject"), source);
    let payload = object(&[
        ("source", string("claude_code/new")),
        ("locator", string(&key(at))),
    ]);
    assert_eq!(event.get("payload"), Some(&payload));
    let agent = id_of(&rig.rows(Table::Message).await[0], "agent");
    assert_eq!(id_of(event, "agent"), agent);
    source
}

/// `take` is refused while the old capture is on, or its log says nothing;
/// `give` while it is on; and both while the adapter's lock is held. Nothing is
/// written then.
#[tokio::test]
async fn neither_is_made_while_the_other_side_runs() {
    let both = Both::new().await;
    let near = both.source("claude_code/p", &both.rig.root.project()).await;
    let own = both.rig.root.write(S1, steps(0, 1).as_bytes());
    let offsets = old_files(&[(&own, int(0))]);
    both.old_position(&near, TRANSCRIPTS, offsets).await;
    let (old, home) = (&both.old, &both.home.0);
    let before = both.rig.counts().await;
    for name in ["superx.log.2026-12-26", "superx.log.2026-12-27"] {
        both.log(name, &[OFF, ON, "another line"]);
        let refused = take(old, home).await.expect_err("it is on");
        assert!(matches!(refused, Error::CaptureIsOn(_)), "{refused}");
        let refused = give(old, home).await.expect_err("it is on");
        assert!(matches!(refused, Error::CaptureIsOn(_)), "{refused}");
    }
    both.log("superx.log.2026-12-28", &[ON, OFF]);
    {
        let _held = daemon::lock(home).expect("the adapter's lock");
        take(old, home).await.expect_err("the lock is held");
        give(old, home).await.expect_err("the lock is held");
    }
    assert!(!carry_path(home).exists());
    std::fs::remove_dir_all(home.join("logs")).expect("no log");
    take(old, home).await.expect_err("its log says nothing");
    assert_eq!(both.rig.counts().await, before);
    give(old, home).await.expect("an instance without its log");
}

/// `check` finds one line missing and one too many, an offset where no line
/// ends, one behind what was handed over, and a transcript that failed.
#[tokio::test]
async fn check_finds_what_the_files_do_not_bear_out() {
    let both = Both::new().await;
    let home = &both.home.0;
    let own = both.rig.root.write(S1, steps(0, 5).as_bytes());
    let mut capture = both.rig.begin_as_it_is().await;
    pass_at(&mut capture, 0).await;
    both.written_down(&capture).await;
    append(&own, steps(5, 1).as_bytes());
    let right = check(home).await.expect("checked");
    assert_eq!(right.wrong, [""; 0]);
    let unread = u64::try_from(steps(5, 1).len()).expect("small");
    assert_eq!((right.lines, right.unread_bytes), (5, unread));

    let path = state_path(home);
    let whole = jsonfile::read::<serde_json::Value>(&path, LIMIT).await;
    let whole = whole.expect("read").expect("there");
    let offset = len(&steps(0, 5));
    for (field, value, why) in [
        ("lines", 4, "4 lines captured"),
        ("lines", 6, "6 lines captured"),
        ("offset", offset - 1, "where no line ends"),
        ("offset", len(&steps(0, 4)), "where the file has 4"),
    ] {
        let mut changed = whole.clone();
        changed["transcripts"][0][field] = value.into();
        put(&path, changed.to_string().as_bytes());
        let found = check(home).await.expect("checked").wrong;
        let [found] = &found[..] else {
            panic!("{why}: {found:?}");
        };
        assert!(found.contains(why), "{found}");
    }
    put(&path, whole.to_string().as_bytes());
    let further = superx_claude_code::rows::Reach {
        offset: u64::try_from(offset).expect("small") + 1,
        lines: 5,
    };
    let handed = Carry {
        taken_at: DateTime::UNIX_EPOCH,
        transcripts: BTreeMap::from([(key(&own), further)]),
        files: BTreeMap::new(),
    };
    let taken: PathBuf = carry_path(home).with_extension("json.taken");
    put(&taken, &serde_json::to_vec(&handed).expect("JSON"));
    let found = check(home).await.expect("checked").wrong;
    assert!(
        found[0].contains("behind where it was handed over"),
        "{found:?}"
    );
}
