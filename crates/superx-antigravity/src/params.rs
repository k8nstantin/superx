//! What the adapter is tuned by. Every tunable is a parameter
//! on its registry entity, set with `superx-antigravity param set
//! <name> <json>`, and runs on the fallback below until it is set (§9). The
//! fallbacks are written here and nowhere else.
//!
//! A value of the wrong shape is refused by name, and never reaches the
//! code. For the seven that say how often, how much and how long, the
//! fallback runs in its place. For the three that say what is captured, or
//! as what (the root, the transcript's pattern, the roles), nothing does: a
//! row is never unwritten, so capture stops until the value is set right.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use superx_jeffe::value::{Number, RecordId, Value};
use superx_jeffe::Kernel;

use crate::line::Roles;
use crate::transcript::Pattern;
use crate::{Error, Result};

/// Where Antigravity keeps its files. A leading `~` is the home folder of
/// the user the adapter runs as.
pub const ROOT_PARAM: &str = "attr_antigravity_root";
const FALLBACK_ROOT: &str = "~/.gemini/antigravity-cli"; // skill-allow: §9-default — agent-format default; the operator overrides via attr_antigravity_root

/// The transcript of a conversation, under the root; its `*` is the
/// conversation id.
pub const TRANSCRIPT_PARAM: &str = "attr_antigravity_transcript";
/// What comes before and after the `*`: `brain/*/.system_generated/logs/transcript_full.jsonl`.
const FALLBACK_TRANSCRIPT: (&str, &str) = ("brain", ".system_generated/logs/transcript_full.jsonl"); // skill-allow: §9-default — agent-format default; the operator overrides via attr_antigravity_transcript

/// The role each line type is captured under; `*` is every other type.
pub const ROLES_PARAM: &str = "attr_antigravity_roles";
const FALLBACK_ROLES: [(&str, &str); 3] = [
    ("USER_INPUT", "user"),
    ("PLANNER_RESPONSE", "assistant"),
    ("GENERIC", "tool"),
];
/// The fallback's role for every other type, its `*`.
const FALLBACK_OTHER_ROLE: &str = "system";

/// Seconds between passes; 0 pauses it.
pub const POLL_SECS_PARAM: &str = "attr_antigravity_poll_secs";
const FALLBACK_POLL_SECS: u64 = 5; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_poll_secs

/// The most read from one transcript in one read, in bytes.
pub const PASS_BYTES_PARAM: &str = "attr_antigravity_pass_bytes";
const FALLBACK_PASS_BYTES: u64 = 8_388_608; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_pass_bytes

/// The time limit of one look at a file or one read of it, and the wait of a
/// paused pass, in seconds. The kernel limits its own calls.
pub const CALL_SECS_PARAM: &str = "attr_antigravity_call_secs";
const FALLBACK_CALL_SECS: u64 = 120; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_call_secs

/// The deepest a line may nest and still have its parsed copy written.
pub const PARSED_DEPTH_PARAM: &str = "attr_antigravity_parsed_depth_max";
const FALLBACK_PARSED_DEPTH: u64 = 15; // skill-allow: §9-const — bootstrap fallback (the kernel's own for Claude Code), overridable by attr_antigravity_parsed_depth_max

/// The longest line that is read and sent to the database, in bytes.
///
/// One message holds its line up to three times (its text, its content, its
/// parsed copy), and a byte that is not UTF-8 is written as three. The
/// database's client sends no more than 64 MiB: three times the most is under
/// that. A copy that would bring a row over it is left out by the kernel.
pub const LINE_BYTES_PARAM: &str = "attr_antigravity_line_bytes_max";
const FALLBACK_LINE_BYTES: u64 = 16_777_216; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_line_bytes_max

/// The longest line that may be allowed: 20 MiB.
const MOST_LINE_BYTES: u64 = 20 << 20; // skill-allow: §9-const — the bound three copies of a line need to stay under the client's 64 MiB, not a policy tunable

/// The pause between two passes while a transcript has bytes unread, in ms.
pub const CATCHUP_PAUSE_PARAM: &str = "attr_antigravity_catchup_pause_ms";
const FALLBACK_CATCHUP_PAUSE_MS: u64 = 100; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_catchup_pause_ms

/// The longest wait between two tries of what keeps failing, in seconds.
pub const RETRY_MAX_PARAM: &str = "attr_antigravity_retry_max_secs";
const FALLBACK_RETRY_MAX_SECS: u64 = 300; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_retry_max_secs

/// The operator's on/off switch, which every module has.
pub const SWITCH: &str = "attr_module_status";

/// Every parameter's name, in the order status lists them.
pub const NAMES: [&str; 10] = [
    ROOT_PARAM,
    TRANSCRIPT_PARAM,
    ROLES_PARAM,
    POLL_SECS_PARAM,
    PASS_BYTES_PARAM,
    CALL_SECS_PARAM,
    PARSED_DEPTH_PARAM,
    LINE_BYTES_PARAM,
    CATCHUP_PAUSE_PARAM,
    RETRY_MAX_PARAM,
];

/// What is captured, and as what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The root, its `~` resolved.
    pub root: PathBuf,
    /// Where a conversation's transcript is, under the root.
    pub transcript: Pattern,
    /// The role each line type is captured under.
    pub roles: Roles,
}

/// The parameters in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Params {
    /// What is captured, and as what: none while one of its three
    /// parameters is refused, and then nothing is captured.
    pub source: Option<Source>,
    /// Seconds between passes; 0 pauses it.
    pub poll_secs: u64,
    /// The most read from one transcript in one read.
    pub pass_bytes: u64,
    /// The time limit of one look at a file or one read, in seconds.
    pub call_secs: u64,
    /// The deepest a line may nest and keep its parsed copy.
    pub parsed_depth_max: u64,
    /// The longest line that is read and sent.
    pub line_bytes_max: u64,
    /// The pause between two passes while catching up, in ms.
    pub catchup_pause_ms: u64,
    /// The longest wait between two tries of what keeps failing.
    pub retry_max_secs: u64,
}

impl Params {
    /// The time limit of one look at a file or one read.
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
        source: r.source(home),
        poll_secs: r.count(&POLL_SECS),
        pass_bytes: r.count(&PASS_BYTES),
        call_secs: r.count(&CALL_SECS),
        parsed_depth_max: r.count(&PARSED_DEPTH),
        line_bytes_max: r.count(&LINE_BYTES),
        catchup_pause_ms: r.count(&CATCHUP_PAUSE_MS),
        retry_max_secs: r.count(&RETRY_MAX_SECS),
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

fn non_empty(v: &Value) -> Option<String> {
    text(v).filter(|s| !s.is_empty()).map(str::to_string)
}

fn roles(v: &Value) -> Option<Roles> {
    let Value::Object(o) = v else { return None };
    o.iter()
        .map(|(t, r)| text(r).map(|s| (t.clone(), s.to_string())))
        .collect::<Option<BTreeMap<_, _>>>()
        .and_then(Roles::new)
}

/// `v` as the whole number, 0 or more, that it is. A number with a fraction
/// is none: the database's own conversion would cut it.
pub(crate) fn whole(v: &Value) -> Option<u64> {
    let Value::Number(Number::Int(i)) = v else {
        return None;
    };
    u64::try_from(*i).ok()
}

fn roles_as_set(roles: &Roles) -> serde_json::Value {
    roles
        .entries()
        .into_iter()
        .map(|(t, r)| (t, serde_json::Value::from(r)))
        .collect()
}

/// Where transcripts are looked for, from the values shown for the root and
/// the pattern: none when either is refused and none is in force.
#[must_use]
pub fn looked_for(
    root: &serde_json::Value,
    transcript: &serde_json::Value,
    home: Option<&Path>,
) -> Option<(PathBuf, Pattern)> {
    let transcript = Pattern::parse(transcript.as_str()?)?;
    Some((expand(root.as_str()?, home), transcript))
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

    /// The three that decide what is captured, or as what: none when one of
    /// them is refused.
    fn source(&mut self, home: Option<&Path>) -> Option<Source> {
        let stops = |name, wanted| Shape {
            name,
            wanted,
            refusal: Refusal::CaptureStops,
        };
        let root = self.read(
            &stops(ROOT_PARAM, "a non-empty string"),
            FALLBACK_ROOT.to_string(),
            non_empty,
            |s| serde_json::Value::from(s.as_str()),
        );
        let transcript = self.read(
            &stops(
                TRANSCRIPT_PARAM,
                "a relative path with exactly one *, which is a whole folder name",
            ),
            Pattern::around(FALLBACK_TRANSCRIPT.0, FALLBACK_TRANSCRIPT.1),
            |v| text(v).and_then(Pattern::parse),
            |p| serde_json::Value::from(p.as_str()),
        );
        let roles = self.read(
            &stops(
                ROLES_PARAM,
                "an object of non-empty strings that holds the key *",
            ),
            Roles::fixed(&FALLBACK_ROLES, FALLBACK_OTHER_ROLE),
            roles,
            roles_as_set,
        );
        Some(Source {
            root: expand(&root?, home),
            transcript: transcript?,
            roles: roles?,
        })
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
        let p = &r.params;
        let source = p.source.as_ref().expect("the fallbacks capture");
        assert_eq!(source.root, PathBuf::from("/h/.gemini/antigravity-cli"));
        assert_eq!(
            source.transcript.as_str(),
            "brain/*/.system_generated/logs/transcript_full.jsonl"
        );
        assert_eq!(
            Some(&source.transcript),
            Pattern::parse("brain/*/.system_generated/logs/transcript_full.jsonl").as_ref()
        );
        let roles: Vec<(&str, &str)> = source.roles.entries().into_iter().collect();
        assert_eq!(
            roles,
            [
                ("*", "system"),
                ("GENERIC", "tool"),
                ("PLANNER_RESPONSE", "assistant"),
                ("USER_INPUT", "user")
            ]
        );
        assert_eq!(
            (p.poll_secs, p.pass_bytes, p.call_secs),
            (5, 8_388_608, 120)
        );
        assert_eq!(
            (
                p.parsed_depth_max,
                p.line_bytes_max,
                p.catchup_pause_ms,
                p.retry_max_secs
            ),
            (15, 16_777_216, 100, 300)
        );
        assert_eq!(r.settings.iter().map(|s| s.name).collect::<Vec<_>>(), NAMES);
        assert!(r
            .settings
            .iter()
            .all(|s| !s.set && !s.refused && s.given.is_none()));
        assert_eq!(
            r.settings[0].value,
            serde_json::json!("~/.gemini/antigravity-cli"), // skill-allow: §9-default — a test's own text of a path under a made-up home
            "the root as it would be set"
        );
    }

    fn wrong() -> HashMap<String, Value> {
        named([
            (ROOT_PARAM, string("")),
            (TRANSCRIPT_PARAM, string("brain/*/*/t.jsonl")),
            (ROLES_PARAM, string("USER_INPUT=user")),
            (POLL_SECS_PARAM, number(-1)),
            (PASS_BYTES_PARAM, number(0)),
            (CALL_SECS_PARAM, string("120")),
            (PARSED_DEPTH_PARAM, number(0)),
            (LINE_BYTES_PARAM, number(0)),
            (CATCHUP_PAUSE_PARAM, Value::Number(Number::Float(5.7))),
            (RETRY_MAX_PARAM, number(0)),
        ])
    }

    #[test]
    fn each_number_of_the_wrong_shape_is_refused_by_name_and_its_fallback_runs() {
        let mut set = wrong();
        set.retain(|name, _| ![ROOT_PARAM, TRANSCRIPT_PARAM, ROLES_PARAM].contains(&name.as_str()));
        let r = from_values(&set, Some(Path::new("/h")));
        assert_eq!(
            r.refused().map(|s| s.name).collect::<Vec<_>>(),
            NAMES[3..],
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
    fn each_of_the_three_that_decide_what_is_captured_stops_it_when_refused() {
        for name in [ROOT_PARAM, TRANSCRIPT_PARAM, ROLES_PARAM] {
            let mut set = wrong();
            set.retain(|n, _| n == name);
            let r = from_values(&set, Some(Path::new("/h")));
            assert_eq!(r.params.source, None, "{name}: no fallback runs");
            let refused: Vec<_> = r.refused().map(|s| (s.name, s.stops, &s.value)).collect();
            assert_eq!(refused, [(name, true, &serde_json::Value::Null)]);
        }
        let all = from_values(&wrong(), None);
        assert_eq!(all.refused().map(|s| s.name).collect::<Vec<_>>(), NAMES);
        assert_eq!(all.refused().filter(|s| s.stops).count(), 3);
    }

    #[test]
    fn a_number_at_its_most_is_taken_and_one_over_it_refused() {
        for (name, most) in [(PARSED_DEPTH_PARAM, 15), (LINE_BYTES_PARAM, 20_971_520)] {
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
    fn where_transcripts_are_looked_for_is_read_back_from_what_is_shown() {
        let r = fallback(Some(Path::new("/h")));
        let source = r.params.source.expect("the fallbacks capture");
        let shown = |i: usize| &r.settings[i].value;
        assert_eq!(
            looked_for(shown(0), shown(1), Some(Path::new("/h"))),
            Some((source.root, source.transcript))
        );
        let none = serde_json::Value::Null;
        assert_eq!(looked_for(shown(0), &none, None), None);
        assert_eq!(looked_for(&none, shown(1), None), None);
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
    fn roles_without_the_star_are_refused_and_a_set_value_runs() {
        let mut roles = superx_jeffe::value::Object::new();
        roles.insert("GENERIC".to_string(), string("assistant"));
        let no_star = named([(ROLES_PARAM, Value::Object(roles.clone()))]);
        assert_eq!(from_values(&no_star, None).refused().count(), 1);
        roles.insert("*".to_string(), string("other"));
        let set = named([
            (ROLES_PARAM, Value::Object(roles)),
            (ROOT_PARAM, string("/abs/root")),
            (TRANSCRIPT_PARAM, string("convs/*/t.jsonl")),
        ]);
        let r = from_values(&set, Some(Path::new("/h")));
        assert_eq!(r.refused().count(), 0);
        let source = r.params.source.expect("every value is right");
        assert_eq!(source.roles.role(Some("GENERIC")), "assistant");
        assert_eq!(source.roles.role(Some("USER_INPUT")), "other");
        assert_eq!(source.root, PathBuf::from("/abs/root"));
        assert_eq!(
            source.transcript.path(Path::new("/r"), "c".as_ref()),
            PathBuf::from("/r/convs/c/t.jsonl")
        );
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
        assert_eq!(expand("~/a", None), PathBuf::from("~/a")); // skill-allow: §9-default — a test's own text of a path under a made-up home
    }
}
