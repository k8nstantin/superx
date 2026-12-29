//! What the adapter is tuned by. Every tunable is a parameter
//! on its registry entity, set with `superx-claude-code param set
//! <name> <json>`, and runs on the fallback below until it is set (§9). The
//! fallbacks are written here and nowhere else.
//!
//! A value of the wrong shape is refused by name, and never reaches the
//! code. For the ten that are numbers the fallback runs in its place. For the
//! one that says what is captured, the root, nothing does: a row is never
//! unwritten, so capture stops until the value is set right.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use superx_jeffe::value::{Number, RecordId, Value};
use superx_jeffe::Kernel;

use crate::{Error, Result};

/// Where Claude Code keeps its projects: one folder, or a list of them. A
/// leading `~` is the home folder of the user the adapter runs as.
pub const ROOT_PARAM: &str = "attr_claude_code_projects_root";
const FALLBACK_ROOT: &str = "~/.claude/projects"; // skill-allow: §9-default — agent-format default; the operator overrides via attr_claude_code_projects_root

/// Seconds between passes; 0 pauses it.
pub const POLL_SECS_PARAM: &str = "attr_claude_code_poll_secs";
const FALLBACK_POLL_SECS: u64 = 2; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_poll_secs

/// The most read from one transcript in one read, in bytes.
pub const PASS_BYTES_PARAM: &str = "attr_claude_code_pass_bytes";
const FALLBACK_PASS_BYTES: u64 = 8_388_608; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_pass_bytes

/// The time limit of one folder's listing, one look at a file or one read of
/// it, and the wait of a paused pass, in seconds. The kernel limits its own calls.
pub const CALL_SECS_PARAM: &str = "attr_claude_code_call_secs";
const FALLBACK_CALL_SECS: u64 = 120; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_call_secs

/// The deepest a line may nest and still have its parsed copy written.
pub const PARSED_DEPTH_PARAM: &str = "attr_claude_code_parsed_depth_max";
const FALLBACK_PARSED_DEPTH: u64 = 15; // skill-allow: §9-const — bootstrap fallback (the kernel's own for Claude Code), overridable by attr_claude_code_parsed_depth_max

/// The longest line that is read and sent to the database, in bytes.
///
/// One message holds its line up to three times (its text, its content, its
/// parsed copy), and a byte that is not UTF-8 is written as three. The
/// database's client sends no more than 64 MiB: three times the most is under
/// that. A copy that would bring a row over it is left out by the kernel.
pub const LINE_BYTES_PARAM: &str = "attr_claude_code_line_bytes_max";
const FALLBACK_LINE_BYTES: u64 = 16_777_216; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_line_bytes_max

/// The longest line that may be allowed: 20 MiB.
const MOST_LINE_BYTES: u64 = 20 << 20; // skill-allow: §9-const — the bound three copies of a line need to stay under the client's 64 MiB, not a policy tunable

/// The largest side file that is read and sent to the database, in bytes.
pub const FILE_BYTES_PARAM: &str = "attr_claude_code_file_bytes_max";
const FALLBACK_FILE_BYTES: u64 = 33_554_432; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_file_bytes_max

/// The largest side file that may be allowed, 60 MiB: the one copy its row
/// holds may be as large as the three copies of the longest line.
const MOST_FILE_BYTES: u64 = MOST_LINE_BYTES * 3;

/// The deepest folder looked into, counted from its project's.
pub const FOLDER_DEPTH_PARAM: &str = "attr_claude_code_folder_depth_max";
const FALLBACK_FOLDER_DEPTH: u64 = 16; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_folder_depth_max

/// The pause between two passes while a transcript has bytes unread, in ms.
pub const CATCHUP_PAUSE_PARAM: &str = "attr_claude_code_catchup_pause_ms";
const FALLBACK_CATCHUP_PAUSE_MS: u64 = 100; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_catchup_pause_ms

/// The longest wait between two tries of what keeps failing, in seconds.
pub const RETRY_MAX_PARAM: &str = "attr_claude_code_retry_max_secs";
const FALLBACK_RETRY_MAX_SECS: u64 = 300; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_retry_max_secs

/// The least time between two writes of what `status` shows, in seconds.
pub const STATUS_SECS_PARAM: &str = "attr_claude_code_status_secs";
const FALLBACK_STATUS_SECS: u64 = 10; // skill-allow: §9-const — bootstrap fallback, overridable by attr_claude_code_status_secs

/// The operator's on/off switch, which every module has.
pub const SWITCH: &str = "attr_module_status";

/// Every parameter's name, in the order status lists them.
pub const NAMES: [&str; 11] = [
    ROOT_PARAM,
    PARSED_DEPTH_PARAM,
    POLL_SECS_PARAM,
    PASS_BYTES_PARAM,
    CALL_SECS_PARAM,
    LINE_BYTES_PARAM,
    FILE_BYTES_PARAM,
    FOLDER_DEPTH_PARAM,
    CATCHUP_PAUSE_PARAM,
    RETRY_MAX_PARAM,
    STATUS_SECS_PARAM,
];

/// The parameters in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Params {
    /// The folders the projects are in, `~` resolved, none twice: none while
    /// the parameter is refused, and then nothing is captured.
    pub roots: Option<Vec<PathBuf>>,
    /// The deepest a line may nest and keep its parsed copy.
    pub parsed_depth_max: u64,
    /// Seconds between passes; 0 pauses it.
    pub poll_secs: u64,
    /// The most read from one transcript in one read.
    pub pass_bytes: u64,
    /// The time limit of one listing, one look or one read, in seconds.
    pub call_secs: u64,
    /// The longest line that is read and sent.
    pub line_bytes_max: u64,
    /// The largest side file that is read and sent.
    pub file_bytes_max: u64,
    /// The deepest folder looked into, counted from its project's.
    pub folder_depth_max: u64,
    /// The pause between two passes while catching up, in ms.
    pub catchup_pause_ms: u64,
    /// The longest wait between two tries of what keeps failing.
    pub retry_max_secs: u64,
    /// The least time between two writes of what status shows.
    pub status_secs: u64,
}

impl Params {
    /// The time limit of one listing, one look or one read.
    #[must_use]
    pub fn call_limit(&self) -> Duration {
        Duration::from_secs(self.call_secs)
    }
}

/// One parameter as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// Its name.
    pub name: &'static str,
    /// The value in force, as it would be set; null when a refused value
    /// stops capture and none is.
    pub value: serde_json::Value,
    /// Whether a value is set (a refused one included).
    pub set: bool,
    /// Whether the value set is of the wrong shape.
    pub refused: bool,
    /// Whether capture is stopped by it: refused, and no fallback runs.
    pub stops: bool,
    /// The shape a value must take.
    pub wanted: &'static str,
    /// The value set, as text, to tell one refused value from the next.
    pub given: Option<String>,
}

/// The parameters in force and how each one stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// The parameters in force.
    pub params: Params,
    /// How each one stands, in the order of [`NAMES`].
    pub settings: Vec<Setting>,
}

impl Resolved {
    /// The parameters set to a value of the wrong shape.
    pub fn refused(&self) -> impl Iterator<Item = &Setting> {
        self.settings.iter().filter(|s| s.refused)
    }
}

/// The parameters as they stand on the adapter's entity, and whether the
/// operator's switch is on: one call for all of them, each by its index.
///
/// # Errors
///
/// The call failed, or the switch holds neither of its two values.
pub async fn resolve(kernel: &Kernel, entity: &RecordId) -> Result<(Resolved, bool)> {
    let mut names = NAMES.to_vec();
    names.push(SWITCH);
    let values = kernel.values(entity, &names).await?;
    let on = switched_on(values.get(SWITCH))?;
    Ok((from_values(&values, home().as_deref()), on))
}

/// Whether the switch is on: it is when nobody ever set it.
pub(crate) fn switched_on(switch: Option<&Value>) -> Result<bool> {
    match switch.map(text) {
        None | Some(Some("enabled")) => Ok(true),
        Some(Some("disabled")) => Ok(false),
        Some(Some(_) | None) => Err(Error::BadSwitch),
    }
}

/// The home folder of the user the adapter runs as.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The parameters from the values set, by name, with `home` standing for a
/// leading `~`. A value not set is its fallback; one of the wrong shape is
/// refused, and what runs in its place depends on what it decides.
#[must_use]
pub fn from_values(values: &HashMap<String, Value>, home: Option<&Path>) -> Resolved {
    let mut r = Resolver {
        values,
        settings: Vec::new(),
    };
    let params = Params {
        roots: r.roots(home),
        parsed_depth_max: r.count(&PARSED_DEPTH),
        poll_secs: r.count(&POLL_SECS),
        pass_bytes: r.count(&PASS_BYTES),
        call_secs: r.count(&CALL_SECS),
        line_bytes_max: r.count(&LINE_BYTES),
        file_bytes_max: r.count(&FILE_BYTES),
        folder_depth_max: r.count(&FOLDER_DEPTH),
        catchup_pause_ms: r.count(&CATCHUP_PAUSE_MS),
        retry_max_secs: r.count(&RETRY_MAX_SECS),
        status_secs: r.count(&STATUS_SECS),
    };
    Resolved {
        params,
        settings: r.settings,
    }
}

/// Every parameter its fallback.
#[must_use]
pub fn fallback(home: Option<&Path>) -> Resolved {
    from_values(&HashMap::new(), home)
}

fn text(v: &Value) -> Option<&str> {
    if let Value::String(s) = v {
        Some(s.as_str())
    } else {
        None
    }
}

/// `v` as the folders it names, as they are written: a text that is not empty,
/// or a list of them that is not.
fn folders(v: &Value) -> Option<Vec<String>> {
    let one = |v: &Value| text(v).filter(|s| !s.is_empty()).map(str::to_string);
    if let Value::Array(list) = v {
        let all: Option<Vec<String>> = list.iter().map(one).collect();
        return all.filter(|all| !all.is_empty());
    }
    one(v).map(|one| vec![one])
}

/// The folders `named`, each once, `~` standing for `home`.
fn resolved<'a>(named: impl Iterator<Item = &'a str>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for folder in named.map(|named| expand(named, home)) {
        if !out.contains(&folder) {
            out.push(folder);
        }
    }
    out
}

/// `v` as the whole number, 0 or more, that it is. A number with a fraction
/// is none: the database's own conversion would cut it.
pub(crate) fn whole(v: &Value) -> Option<u64> {
    let Value::Number(Number::Int(i)) = v else {
        return None;
    };
    u64::try_from(*i).ok()
}

/// Where the projects are, from the value shown for the root: none when it is
/// refused and none is in force.
#[must_use]
pub fn looked_for(shown: &serde_json::Value, home: Option<&Path>) -> Option<Vec<PathBuf>> {
    let list = shown
        .as_array()
        .map_or(std::slice::from_ref(shown), Vec::as_slice);
    let named: Option<Vec<&str>> = list.iter().map(serde_json::Value::as_str).collect();
    Some(resolved(named?.into_iter(), home))
}

/// `path` with a leading `~` standing for `home`; as given when there is no
/// home to stand for it.
fn expand(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        (Some(_) | None, Some(_) | None) => PathBuf::from(path),
    }
}

/// What runs while a parameter's value is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    /// Its fallback.
    FallbackRuns,
    /// Nothing: capture stops.
    CaptureStops,
}

/// What a parameter is, whatever its value.
struct Shape {
    name: &'static str,
    wanted: &'static str,
    refusal: Refusal,
}

/// A parameter that is a whole number: the least and the most it may be, and
/// what it is when it is not set.
struct Count {
    name: &'static str,
    wanted: &'static str,
    least: u64,
    most: u64,
    fallback: u64,
}

const ZERO_OR_MORE: &str = "a whole number, 0 or more";
const ONE_OR_MORE: &str = "a whole number, 1 or more";

impl Count {
    const fn from(least: u64, name: &'static str, fallback: u64) -> Self {
        Self {
            name,
            wanted: if least == 0 {
                ZERO_OR_MORE
            } else {
                ONE_OR_MORE
            },
            least,
            most: u64::MAX,
            fallback,
        }
    }
}

const POLL_SECS: Count = Count::from(0, POLL_SECS_PARAM, FALLBACK_POLL_SECS);
const PASS_BYTES: Count = Count::from(1, PASS_BYTES_PARAM, FALLBACK_PASS_BYTES);
const CALL_SECS: Count = Count::from(1, CALL_SECS_PARAM, FALLBACK_CALL_SECS);
const CATCHUP_PAUSE_MS: Count = Count::from(0, CATCHUP_PAUSE_PARAM, FALLBACK_CATCHUP_PAUSE_MS);
const FOLDER_DEPTH: Count = Count::from(1, FOLDER_DEPTH_PARAM, FALLBACK_FOLDER_DEPTH);
const STATUS_SECS: Count = Count::from(1, STATUS_SECS_PARAM, FALLBACK_STATUS_SECS);
const RETRY_MAX_SECS: Count = Count::from(1, RETRY_MAX_PARAM, FALLBACK_RETRY_MAX_SECS);
/// The most is what the kernel copies.
const PARSED_DEPTH: Count = Count {
    wanted: "a whole number, 1 to 15",
    most: 15,
    ..Count::from(1, PARSED_DEPTH_PARAM, FALLBACK_PARSED_DEPTH)
};
const LINE_BYTES: Count = Count {
    wanted: "a whole number, 1 to 20971520",
    most: MOST_LINE_BYTES,
    ..Count::from(1, LINE_BYTES_PARAM, FALLBACK_LINE_BYTES)
};
const FILE_BYTES: Count = Count {
    wanted: "a whole number, 1 to 62914560",
    most: MOST_FILE_BYTES,
    ..Count::from(1, FILE_BYTES_PARAM, FALLBACK_FILE_BYTES)
};

/// Reads typed values out of the set parameters, noting how each stands.
struct Resolver<'a> {
    values: &'a HashMap<String, Value>,
    settings: Vec<Setting>,
}

impl Resolver<'_> {
    /// What the parameter `shape` names is in force as: none when its value
    /// is refused and that stops capture.
    fn read<T>(
        &mut self,
        shape: &Shape,
        fallback: T,
        parse: impl Fn(&Value) -> Option<T>,
        show: impl Fn(&T) -> serde_json::Value,
    ) -> Option<T> {
        let set = self.values.get(shape.name);
        let parsed = set.and_then(parse);
        let refused = set.is_some() && parsed.is_none();
        let stops = refused && shape.refusal == Refusal::CaptureStops;
        let value = if stops {
            None
        } else {
            Some(parsed.unwrap_or(fallback))
        };
        self.settings.push(Setting {
            name: shape.name,
            value: value.as_ref().map_or(serde_json::Value::Null, show),
            set: set.is_some(),
            refused,
            stops,
            wanted: shape.wanted,
            given: set.map(|v| format!("{v:?}")),
        });
        value
    }

    /// Where the projects are: none when the value is refused.
    fn roots(&mut self, home: Option<&Path>) -> Option<Vec<PathBuf>> {
        let shape = Shape {
            name: ROOT_PARAM,
            wanted: "a text that is not empty, or a list of them that is not empty",
            refusal: Refusal::CaptureStops,
        };
        let fallback = vec![FALLBACK_ROOT.to_string()];
        // One folder is shown as it would be set alone, more as their list.
        let show = |named: &Vec<String>| match named.as_slice() {
            [one] => serde_json::Value::from(one.as_str()),
            more => serde_json::Value::from(more),
        };
        let named = self.read(&shape, fallback, folders, show)?;
        Some(resolved(named.iter().map(String::as_str), home))
    }

    /// The whole number `count` says.
    fn count(&mut self, count: &Count) -> u64 {
        let shape = Shape {
            name: count.name,
            wanted: count.wanted,
            refusal: Refusal::FallbackRuns,
        };
        let parse = |v: &Value| whole(v).filter(|n| (count.least..=count.most).contains(n));
        self.read(&shape, count.fallback, parse, |&n| {
            serde_json::Value::from(n)
        })
        .unwrap_or(count.fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(i: i64) -> Value {
        Value::Number(Number::Int(i))
    }

    fn string(s: &str) -> Value {
        Value::String(s.to_string())
    }

    fn named<const N: usize>(values: [(&str, Value); N]) -> HashMap<String, Value> {
        values.map(|(name, v)| (name.to_string(), v)).into()
    }

    #[test]
    fn the_fallbacks_are_the_ones_the_spec_names() {
        let r = fallback(Some(Path::new("/h")));
        let wanted = Params {
            roots: Some(vec![PathBuf::from("/h/.claude/projects")]),
            parsed_depth_max: 15,
            poll_secs: 2,
            pass_bytes: 8_388_608,
            call_secs: 120,
            line_bytes_max: 16_777_216,
            file_bytes_max: 33_554_432,
            folder_depth_max: 16,
            catchup_pause_ms: 100,
            retry_max_secs: 300,
            status_secs: 10,
        };
        assert_eq!(r.params, wanted);
        assert_eq!(r.settings.iter().map(|s| s.name).collect::<Vec<_>>(), NAMES);
        assert!(r
            .settings
            .iter()
            .all(|s| !s.set && !s.refused && s.given.is_none()));
        assert_eq!(
            r.settings[0].value,
            serde_json::json!("~/.claude/projects"), // skill-allow: §9-default — a test's own text of a path under a made-up home
            "the root as it would be set"
        );
    }

    fn list(entries: impl IntoIterator<Item = Value>) -> Value {
        Value::Array(entries.into_iter().collect::<Vec<_>>().into())
    }

    #[test]
    fn each_number_of_the_wrong_shape_is_refused_by_name_and_its_fallback_runs() {
        let set = named([
            (PARSED_DEPTH_PARAM, number(0)),
            (POLL_SECS_PARAM, number(-1)),
            (PASS_BYTES_PARAM, number(0)),
            (CALL_SECS_PARAM, string("120")),
            (LINE_BYTES_PARAM, number(0)),
            (FILE_BYTES_PARAM, list([number(5)])),
            (FOLDER_DEPTH_PARAM, number(0)),
            (CATCHUP_PAUSE_PARAM, Value::Number(Number::Float(5.7))),
            (RETRY_MAX_PARAM, number(0)),
            (STATUS_SECS_PARAM, number(0)),
        ]);
        let r = from_values(&set, Some(Path::new("/h")));
        assert_eq!(
            r.refused().map(|s| s.name).collect::<Vec<_>>(),
            NAMES[1..],
            "each one refused by name"
        );
        assert_eq!(
            r.params,
            fallback(Some(Path::new("/h"))).params,
            "and each runs on its fallback"
        );
        assert!(r
            .refused()
            .all(|s| s.set && s.given.is_some() && !s.stops && !s.value.is_null()));
    }

    #[test]
    fn a_root_of_the_wrong_shape_stops_capture_one_wrong_entry_of_a_list_too() {
        for wrong in [
            string(""),
            number(7),
            Value::None,
            list([]),
            list([string("/a"), number(7)]),
            list([string("/a"), string("")]),
        ] {
            let r = from_values(&named([(ROOT_PARAM, wrong)]), Some(Path::new("/h")));
            assert_eq!(r.params.roots, None, "no fallback runs");
            let refused: Vec<_> = r.refused().map(|s| (s.name, s.stops, &s.value)).collect();
            assert_eq!(refused, [(ROOT_PARAM, true, &serde_json::Value::Null)]);
        }
    }

    #[test]
    fn a_number_at_its_most_is_taken_and_one_over_it_refused() {
        for (name, most) in [
            (PARSED_DEPTH_PARAM, 15),
            (LINE_BYTES_PARAM, 20_971_520),
            (FILE_BYTES_PARAM, 62_914_560),
        ] {
            let r = from_values(&named([(name, number(most))]), None);
            assert_eq!(r.refused().count(), 0, "{name}");
            let r = from_values(&named([(name, number(most + 1))]), None);
            let refused: Vec<_> = r.refused().map(|s| (s.name, s.stops)).collect();
            assert_eq!(refused, [(name, false)]);
            assert_eq!(r.params, fallback(None).params, "{name}: its fallback runs");
        }
        assert_eq!(
            superx_jeffe::MOST_LEVELS,
            15,
            "the most the kernel copies is the most that may be asked"
        );
    }

    #[test]
    fn the_switch_is_on_until_it_says_disabled_and_any_other_value_is_an_error() {
        assert!(switched_on(None).expect("never set"));
        assert!(switched_on(Some(&string("enabled"))).expect("on"));
        assert!(!switched_on(Some(&string("disabled"))).expect("off"));
        for wrong in [string("off"), number(0), Value::None] {
            assert!(matches!(switched_on(Some(&wrong)), Err(Error::BadSwitch)));
        }
    }

    #[test]
    fn one_folder_or_a_list_of_them_each_once_and_read_back_from_what_is_shown() {
        let home = Some(Path::new("/h"));
        let two = list([string("/a"), string("/h/b"), string("~/b")]); // skill-allow: §9-default — a test's own text of a path under a made-up home
        for (set, roots) in [
            (string("/a"), vec!["/a"]),
            (list([string("/a")]), vec!["/a"]),
            (two, vec!["/a", "/h/b"]),
        ] {
            let r = from_values(&named([(ROOT_PARAM, set)]), home);
            let roots: Vec<PathBuf> = roots.into_iter().map(PathBuf::from).collect();
            assert_eq!(r.refused().count(), 0);
            assert_eq!(
                looked_for(&r.settings[0].value, home).as_ref(),
                Some(&roots)
            );
            assert_eq!(r.params.roots, Some(roots));
        }
        assert_eq!(looked_for(&serde_json::Value::Null, home), None);
    }

    #[test]
    fn zero_pauses_and_a_zero_catch_up_pause_are_values_not_refusals() {
        let set = named([
            (POLL_SECS_PARAM, number(0)),
            (CATCHUP_PAUSE_PARAM, number(0)),
        ]);
        let r = from_values(&set, None);
        assert_eq!(r.refused().count(), 0);
        assert_eq!((r.params.poll_secs, r.params.catchup_pause_ms), (0, 0));
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder_and_stays_as_given_without_one() {
        assert_eq!(expand("~", Some(Path::new("/h"))), PathBuf::from("/h"));
        assert_eq!(
            expand("~/a/b", Some(Path::new("/h"))), // skill-allow: §9-default — a test's own text of a path under a made-up home
            PathBuf::from("/h/a/b")
        );
        assert_eq!(
            expand("~other/a", Some(Path::new("/h"))),
            PathBuf::from("~other/a")
        );
        assert_eq!(expand("~", None), PathBuf::from("~"));
    }
}
