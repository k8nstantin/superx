//! What the program is tuned by. Every tunable is a parameter on its entity,
//! set with `superx param set dashboard NAME JSON`, and runs on its fallback
//! until it is set. The fallbacks are in one file, `fallbacks.json`, and
//! nowhere else.
//!
//! A value of the wrong shape never reaches the code: the fallback runs in its
//! place, and it is named as refused.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use chrono::TimeDelta;
use regex::Regex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use superx_jeffe::value::Value;

use crate::bands::{Bands, Guarded, Lists, Score};
use crate::models::Model;
use crate::range::Range;
use crate::signs::{Gate, Signs};
use crate::standing::Comparing;
use crate::states::Quiet;
use crate::stats::systems::Program;
use crate::tools::{Scratch, Tools};
use crate::waits::Pace;

/// Every parameter's name and fallback.
const FALLBACKS: &str = include_str!("fallbacks.json");

/// The ports no browser opens, of those from 6000 up.
const BLOCKED: [std::ops::RangeInclusive<u16>; 6] = [
    6000..=6000,
    6566..=6566,
    6665..=6669,
    6679..=6679,
    6697..=6697,
    10080..=10080,
];

/// What an expression must be.
#[derive(Debug, Clone, Copy)]
enum Form {
    /// Any: it only finds.
    Any,
    /// With one group, which is what it finds.
    OneGroup,
}

/// Expressions, tried in their order.
#[derive(Debug, Clone, Default)]
pub struct Patterns(Vec<Regex>);

impl Patterns {
    /// The expressions of `texts`, each of its form.
    fn parse(texts: &[String], form: Form) -> Option<Self> {
        let one = |text: &String| {
            let made = Regex::new(text).ok()?;
            let is_of_form = match form {
                Form::Any => true,
                Form::OneGroup => made.captures_len() == 2,
            };
            is_of_form.then_some(made)
        };
        texts.iter().map(one).collect::<Option<Vec<_>>>().map(Self)
    }

    /// The expressions, as written.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        self.0.iter().map(ToString::to_string).collect()
    }

    /// Whether one of them finds something in `text`.
    #[must_use]
    pub fn find(&self, text: &str) -> bool {
        self.0.iter().any(|pattern| pattern.is_match(text))
    }

    /// What the first that finds something finds in `text`.
    #[must_use]
    pub fn first<'a>(&self, text: &'a str) -> Option<&'a str> {
        let found = |pattern: &Regex| Some(pattern.captures(text)?.get(1)?.as_str());
        self.0.iter().find_map(found)
    }

    /// Everything each of them finds in `text`, in their order.
    pub fn every<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> {
        let all = move |pattern: &'a Regex| pattern.captures_iter(text);
        let group = |found: regex::Captures<'a>| found.get(1).map(|group| group.as_str());
        self.0.iter().flat_map(all).filter_map(group)
    }
}

/// How a refused call is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    /// How the text begins.
    pub begins: String,
    /// What it holds besides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<String>,
    /// Who refused.
    pub by: String,
}

/// An adapter that is asked how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    /// Its name on the pages.
    pub name: String,
    /// The agent it captures.
    pub agent: String,
    /// Its program.
    pub program: String,
}

/// When a box turns yellow or red, and when there is too little to judge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// An adapter is behind when bytes waited this long.
    pub behind_secs: u64,
    /// A context is full from here, in percent.
    pub context_pct: f64,
    /// Commands fail too often from here, in percent.
    pub failed_pct: f64,
    /// This much landed without a test run is said.
    pub unchecked_lines: u64,
    /// Under this many turns a model is not judged.
    pub few_turns: u64,
    /// Under this many tokens written a day has no lines for a million tokens.
    pub value_tokens: u64,
    /// A landing of more lines than this is drawn apart.
    pub apart_lines: u64,
}

/// Which model's token is the one size, and when a model has a size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeOf {
    /// The id of the model of the one size; empty for the one that wrote the
    /// most.
    pub model: String,
    /// The least replies of text alone a size is made of.
    pub min_replies: u64,
}

/// When a sentence of "What could be better" is shown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Advice {
    /// Emptied this often in a day.
    pub emptied_times: u64,
    /// A pause this long.
    pub pause_secs: u64,
    /// This many tokens stored again after it.
    pub stored_again_tokens: u64,
    /// This many hours of commands in a week.
    pub commands_hours: f64,
    /// Tokens of one reply read above this many.
    pub read_above_tokens: u64,
}

/// The spans and counts of what a session changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spans {
    /// An edit this long after a turn of the operator was asked for.
    pub steering_secs: u64,
    /// A file written this often is one it came back to.
    pub revisit_at: u64,
    /// How many files a session names.
    pub files_now: usize,
    /// How many files one command names that it looks at.
    pub files_of_a_call: usize,
    /// Sessions that wrote inside one stretch of this length worked at once.
    pub at_once_secs: u32,
    /// A range longer than this is drawn day by day, not hour by hour.
    pub by_day_after_hours: u32,
}

impl Spans {
    fn is_sound(&self) -> bool {
        let Self {
            steering_secs,
            revisit_at,
            files_now,
            files_of_a_call,
            at_once_secs,
            by_day_after_hours,
        } = *self;
        steering_secs.min(revisit_at) >= 1
            && files_now.min(files_of_a_call) >= 1
            && at_once_secs.min(by_day_after_hours) >= 1
    }
}

/// The waits of each loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paces {
    /// Of the passes over the database.
    pub passes: Pace,
    /// Between two looks at the main lines.
    pub git: Pace,
    /// Between two rounds of questions to GitHub.
    pub github: Pace,
    /// Between two questions to the adapters.
    pub adapters: Pace,
}

/// The parameters in force.
#[derive(Debug, Clone)]
pub struct Params {
    /// Where the page is.
    pub port: u16,
    /// How many days back it reads.
    pub days: u32,
    /// The most characters asked for at once.
    pub batch_chars: u64,
    /// The time limit of one command, one read and one answer.
    pub command: Duration,
    /// The waits of the loops.
    pub paces: Paces,
    /// How often a page asks again.
    pub page: Duration,
    /// When a session is paused, and when it has ended.
    pub quiet: Quiet,
    /// The pause that ends a sitting.
    pub sitting: TimeDelta,
    /// What a sitting lasts after its last turn.
    pub sitting_tail: TimeDelta,
    /// The names the operator's landings carry.
    pub authors: Vec<String>,
    /// Where a product's work lands, when it is not its own main line.
    pub mainline_refs: BTreeMap<String, String>,
    /// A product's name in place of another.
    pub products: BTreeMap<String, String>,
    /// How a task is found in a name.
    pub task_patterns: Patterns,
    /// The tools whose time is the wait for the operator.
    pub asking: Vec<String>,
    /// How a refused call is known.
    pub refusals: Vec<Refusal>,
    /// Which commands are tests.
    pub test_commands: Patterns,
    /// The endings of files that are documents.
    pub document_files: Vec<String>,
    /// The models.
    pub models: Vec<Model>,
    /// The one size.
    pub size: SizeOf,
    /// The adapters.
    pub adapters: Vec<Adapter>,
    /// When a box turns.
    pub limits: Limits,
    /// When a sentence is shown.
    pub advice: Advice,
    /// The span the page Status opens with.
    pub default_range: Range,
    /// How many messages the newest are.
    pub newest_rows: u64,
    /// What a tool does.
    pub tools: Tools,
    /// The spans and counts of what a session changed.
    pub spans: Spans,
    /// Where an agent keeps what is not the work.
    pub scratch: Scratch,
    /// What is looked for in answers.
    pub signs: Signs,
    /// When a number of the page Status turns.
    pub bands: Bands,
    /// The files a change of which is counted by itself.
    pub guarded: Vec<Guarded>,
    /// How a branch is scored.
    pub score: Score,
    /// How many the lists name.
    pub lists: Lists,
    /// The bounds and spans of the model comparison.
    pub comparing: Comparing,
    /// The files whose lines are no code anybody wrote.
    pub not_code: Patterns,
    /// The programs the section Systems names.
    pub programs: Vec<Program>,
    /// Where a session opens until its own page is built.
    pub sessions_at: String,
}

/// The parameters in force, and which were refused.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The parameters in force.
    pub params: Params,
    /// Each that was refused, by its name, and the value that was set.
    pub refused: BTreeMap<String, String>,
}

/// Every parameter's name.
///
/// # Errors
///
/// As [`resolve`].
pub fn names() -> serde_json::Result<Vec<&'static str>> {
    let all: BTreeMap<&'static str, Json> = serde_json::from_str(FALLBACKS)?;
    Ok(all.into_keys().collect())
}

/// The parameters from the values set.
///
/// # Errors
///
/// The program's own fallbacks are not of their shape: a fault of the build,
/// which a test holds.
pub fn resolve(set: &HashMap<String, Value>) -> serde_json::Result<Resolved> {
    let mut from = Resolver {
        fallbacks: serde_json::from_str(FALLBACKS)?,
        set,
        refused: BTreeMap::new(),
    };
    let params = Params {
        port: from.read("port", |port| is_open_to_browsers(*port))?,
        days: from.read("days", |days| (1..=60).contains(days))?,
        batch_chars: from.read("batch_chars", |chars| (1..=8_000_000).contains(chars))?,
        command: from.secs("command_secs", 1)?,
        paces: from.paces()?,
        page: from.secs("page_secs", 1)?,
        quiet: from.quiet()?,
        sitting: seconds(from.number("sitting_secs", 1)?),
        sitting_tail: seconds(from.number("sitting_tail_secs", 0)?),
        authors: from.read("authors", |_| true)?,
        mainline_refs: from.read("mainline_refs", |refs: &BTreeMap<String, String>| {
            refs.values().all(|name| is_ref(name))
        })?,
        products: from.read("products", |_| true)?,
        task_patterns: from.patterns("task_patterns", Form::OneGroup)?,
        asking: from.read("asking", |_| true)?,
        refusals: from.read("refusals", |all: &Vec<Refusal>| {
            all.iter().all(|r| !r.begins.is_empty())
        })?,
        test_commands: from.patterns("test_commands", Form::Any)?,
        document_files: from.read("document_files", |_| true)?,
        models: from.read("models", |all: &Vec<Model>| all.iter().all(Model::is_sound))?,
        adapters: from.read("adapters", |all: &Vec<Adapter>| {
            all.iter().all(|a| !a.program.is_empty())
        })?,
        limits: from.read("limits", |l: &Limits| {
            l.context_pct >= 0.0 && l.failed_pct >= 0.0
        })?,
        advice: from.read("advice", |a: &Advice| a.commands_hours >= 0.0)?,
        size: from.read("size", |s: &SizeOf| s.min_replies >= 1)?,
        default_range: from.read("default_range", |_| true)?,
        newest_rows: from.number("newest_rows", 1)?,
        tools: from.read("tools", |_| true)?,
        spans: from.read("work", Spans::is_sound)?,
        scratch: from.read("scratch", Scratch::is_sound)?,
        signs: from.signs()?,
        bands: from.read("bands", Bands::is_sound)?,
        guarded: from.read("bright_line", |all: &Vec<Guarded>| {
            all.iter().all(Guarded::is_sound)
        })?,
        score: from.read("branch_score", Score::is_sound)?,
        lists: from.read("lists", Lists::is_sound)?,
        comparing: from.read("compare", Comparing::is_sound)?,
        not_code: from.patterns("not_code", Form::Any)?,
        programs: from.read("programs", |all: &Vec<Program>| {
            all.iter().all(Program::is_sound)
        })?,
        sessions_at: from.read("sessions_at", |at: &String| is_on_this_mac(at))?,
    };
    Ok(Resolved {
        params,
        refused: from.refused,
    })
}

/// A count of seconds as a span; one past all reckoning is the longest.
fn seconds(count: u64) -> TimeDelta {
    i64::try_from(count)
        .ok()
        .and_then(TimeDelta::try_seconds)
        .unwrap_or(TimeDelta::MAX / 4)
}

/// Whether a browser opens this port, of those the operator allows.
fn is_open_to_browsers(port: u16) -> bool {
    BLOCKED.first().is_some_and(|first| port >= *first.start())
        && !BLOCKED.iter().any(|range| range.contains(&port))
}

/// Whether an address is a page on this Mac.
fn is_on_this_mac(address: &str) -> bool {
    let own = ["http://127.0.0.1:", "http://localhost:"];
    own.iter().any(|begins| address.starts_with(begins))
}

/// Whether a name can be a ref, and is not taken for an option.
fn is_ref(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.contains(char::is_whitespace)
}

/// Reads typed values, set or fallback, and keeps which were refused.
struct Resolver<'a> {
    fallbacks: BTreeMap<String, Json>,
    set: &'a HashMap<String, Value>,
    refused: BTreeMap<String, String>,
}

impl Resolver<'_> {
    /// The value set when `parse` takes it, else the fallback.
    fn take<T>(&mut self, name: &str, parse: impl Fn(Json) -> Option<T>) -> serde_json::Result<T> {
        use serde::de::Error as _;
        let name = format!("attr_dashboard_{name}");
        if let Some(set) = self.set.get(&name) {
            let json = set.clone().into_json_value();
            let given = json.to_string();
            if let Some(value) = parse(json) {
                return Ok(value);
            }
            self.refused.insert(name.clone(), given);
        }
        let fallback = self.fallbacks.get(&name).cloned();
        fallback.and_then(parse).ok_or_else(|| {
            serde_json::Error::custom(format!("{name} has no fallback of its shape"))
        })
    }

    fn read<T: DeserializeOwned>(
        &mut self,
        name: &str,
        is_sound: impl Fn(&T) -> bool,
    ) -> serde_json::Result<T> {
        self.take(name, |json| {
            serde_json::from_value(json)
                .ok()
                .filter(|value| is_sound(value))
        })
    }

    fn number(&mut self, name: &str, least: u64) -> serde_json::Result<u64> {
        self.read(name, |number: &u64| *number >= least)
    }

    fn secs(&mut self, name: &str, least: u64) -> serde_json::Result<Duration> {
        self.number(name, least).map(Duration::from_secs)
    }

    fn paces(&mut self) -> serde_json::Result<Paces> {
        let most = self.secs("retry_max_secs", 1)?;
        let with_more = Duration::from_millis(self.number("catchup_pause_ms", 0)?);
        let mut pace = |name: &str, least: u64| -> serde_json::Result<Pace> {
            let every = self.secs(name, least)?;
            Ok(Pace {
                every,
                with_more,
                most,
            })
        };
        Ok(Paces {
            passes: pace("poll_secs", 1)?,
            git: pace("git_secs", 1)?,
            github: pace("github_secs", 60)?,
            adapters: pace("adapters_secs", 1)?,
        })
    }

    /// A session is paused before it has ended: where the pause is set past
    /// the fallback of the end, the end is right after it.
    fn quiet(&mut self) -> serde_json::Result<Quiet> {
        let paused = self.number("running_secs", 1)?;
        let is_set = self.set.contains_key("attr_dashboard_ended_secs");
        let ended = self.read("ended_secs", |secs: &u64| *secs > paused || !is_set)?;
        Ok(Quiet {
            paused: seconds(paused),
            ended: seconds(ended.max(paused.saturating_add(1))),
        })
    }

    fn signs(&mut self) -> serde_json::Result<Signs> {
        Ok(Signs {
            gates: self.read("gates", |all: &Vec<Gate>| all.iter().all(Gate::is_sound))?,
            secrets: self.patterns("secrets", Form::Any)?,
        })
    }

    fn patterns(&mut self, name: &str, form: Form) -> serde_json::Result<Patterns> {
        self.take(name, |json| {
            let texts: Vec<String> = serde_json::from_value(json).ok()?;
            Patterns::parse(&texts, form)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use superx_jeffe::value::SurrealValue as _;

    fn with(name: &str, value: &Json) -> Resolved {
        let value = Value::from_value(value.clone().into_value()).expect("a value");
        resolve(&HashMap::from([(name.to_string(), value)])).expect("resolved")
    }

    #[test]
    fn every_fallback_is_of_its_shape_and_every_one_is_read() {
        let none = resolve(&HashMap::new()).expect("resolved");
        assert!(none.refused.is_empty());
        assert_eq!((none.params.port, none.params.days), (6001, 30));
        assert_eq!(none.params.models.len(), 8);
        // One that nothing reads is never refused.
        for name in names().expect("the names") {
            let refused = with(name, &json!({ "no": ["such", "shape"] })).refused;
            assert!(refused.contains_key(name), "{name} is not read");
        }
    }

    #[test]
    fn a_value_of_the_wrong_shape_runs_on_the_fallback_and_is_named() {
        for (name, wrong) in [
            ("port", json!(5150)),
            ("port", json!(6000)),
            ("port", json!(6667)),
            ("port", json!(70_000)),
            ("days", json!(0)),
            ("days", json!(61)),
            ("days", json!("30")),
            ("poll_secs", json!(0)),
            ("poll_secs", json!(1.5)),
            ("batch_chars", json!(8_000_001)),
            ("command_secs", json!(-1)),
            ("github_secs", json!(59)),
            ("ended_secs", json!(300)),
            ("authors", json!(["a", 1])),
            ("mainline_refs", json!({ "kite": "--exec=x" })),
            ("task_patterns", json!(["([A-Z]+"])),
            ("task_patterns", json!(["([A-Z]+)-([0-9]+)"])),
            ("task_patterns", json!(["[A-Z]+"])),
            ("test_commands", json!(["(a)(b)", "("])),
            ("refusals", json!([{ "begins": "", "by": "x" }])),
            (
                "models",
                json!([{ "id": "m", "name": "M", "in": 4, "out": 20, "cached": 1, "colour": "#000000" }]),
            ),
            ("adapters", json!([{ "name": "A" }])),
            ("limits", json!({ "behind_secs": 1 })),
            ("advice", json!(null)),
            (
                "advice",
                json!({ "min_usd": 1, "emptied_times": 5, "pause_secs": 3600, "stored_again_tokens": 50000, "commands_hours": 2, "read_above_tokens": 150000 }),
            ),
            ("size", json!({ "model": "", "min_replies": 0 })),
            ("default_range", json!("2h")),
            ("newest_rows", json!(0)),
            ("tools", json!({ "write": ["Write"] })),
            (
                "work",
                json!({ "steering_secs": 600, "revisit_at": 0, "files_now": 4, "files_of_a_call": 8, "at_once_secs": 300, "by_day_after_hours": 72 }),
            ),
            ("sessions_at", json!("https://example.org/")),
            ("sessions_at", json!("javascript:alert(1)")),
        ] {
            refuses(name, &wrong);
        }
    }

    #[test]
    fn a_wrong_shape_of_what_the_sections_count_by_is_named_too() {
        for (name, wrong) in [
            ("scratch", json!({ "begins": [""], "holds": [] })),
            ("gates", json!([{ "name": "test", "passes": "ok" }])),
            ("secrets", json!(["("])),
            ("bands", json!({ "churn_ok": 25 })),
            ("bright_line", json!([{ "ends": "" }])),
            (
                "branch_score",
                json!({ "steering": 0, "kept": 0, "tests": 0, "tools": 0 }),
            ),
            (
                "lists",
                json!({ "long": 12, "short": 8, "line_chars": 160, "weeks": 0, "minutes": 60 }),
            ),
            (
                "programs",
                json!([{ "name": "A", "does": "it", "known_by": "port" }]),
            ),
            ("compare", json!({ "standing_files": 0 })),
            ("not_code", json!(["("])),
        ] {
            refuses(name, &wrong);
        }
    }

    fn refuses(name: &str, wrong: &Json) {
        let name = format!("attr_dashboard_{name}");
        let resolved = with(&name, wrong);
        assert_eq!(resolved.refused.len(), 1, "{name} = {wrong}");
        assert_eq!(resolved.refused.get(&name), Some(&wrong.to_string()));
        assert_eq!(resolved.params.port, 6001);
    }

    #[test]
    fn a_value_of_the_right_shape_is_in_force() {
        let ours = with("attr_dashboard_task_patterns", &json!(["^t([0-9]+)"]));
        assert!(ours.refused.is_empty());
        assert_eq!(ours.params.task_patterns.first("t42_x"), Some("42"));
        assert_eq!(with("attr_dashboard_port", &json!(6002)).params.port, 6002);
        let running = with("attr_dashboard_running_secs", &json!(7200))
            .params
            .quiet;
        assert!(
            running.ended > running.paused,
            "ended is never before paused"
        );
    }

    #[test]
    fn a_task_is_found_in_the_name_of_a_branch() {
        let patterns = crate::made::fallbacks().task_patterns;
        for (branch, task) in [
            ("ABC-1234-the-model", Some("ABC-1234")),
            ("fix/ABC-7", Some("ABC-7")),
            ("feat/631-reader", Some("631")),
            ("28_split_four", Some("28")),
            ("28", Some("28")),
            ("main", None),
            ("v2-notes", None),
            ("feat/x-2026", None),
        ] {
            assert_eq!(patterns.first(branch), task, "{branch}");
        }
        let subject = "kite: a tail (#631) (#633)";
        assert_eq!(patterns.every(subject).collect::<Vec<_>>(), ["631", "633"]);
    }
}
