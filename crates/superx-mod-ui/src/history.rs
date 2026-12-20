//! All of history's figures, folded as its rows are read (#587).
//!
//! Every range of the Status page shows three figures of all history beside
//! its own, and its deep panels are all of history: each was a query over a
//! whole table, asked again at every poll. On 277,613 messages and 759,129
//! events one such query took two minutes and more (2026-12-20), passed its
//! limit, was left running in the substrate and asked again, and the page
//! showed an error where its figures were.
//!
//! [`crate::tally::Tally`] already reads every message and every event
//! once, in the order of their ids, then only the new ones. This folds the
//! same rows, as they pass, into what those queries grouped:
//! - a reply, as [`crate::insights`] counts one: the rows that share an
//!   agent, a model and a reply key, at the earliest time any of them says
//!   it happened, with the largest of each token counter;
//! - each reply key's largest output tokens, among the rows that carry a
//!   usage: the output total every range shows;
//! - the events of each kind and name, and the newest of them;
//! - the events captured within the last hour.

use std::collections::{HashMap, VecDeque};

use chrono::{DateTime, TimeDelta, Utc};
use superx_kernel::types::{Object, Value};

use crate::thrown::{key_of, obj, time_of};

/// How far back the events' capture times are kept: what
/// [`History::events_since`] can be asked about.
pub const RECENT_SECS: i64 = 3600; // skill-allow: §9-const — display window for the capture-lag tile

/// The rows that tell one reply: its agent, its model and its reply key.
type ReplyKey = (Option<String>, Option<String>, String);

/// One reply, folded from its rows.
#[derive(Clone, Copy, Debug)]
pub struct Reply {
    /// The earliest time any of its rows says it happened.
    pub at: DateTime<Utc>,
    /// Sent fresh, the largest any row states.
    pub input: i64,
    /// Written, reasoning included.
    pub output: i64,
    /// Read from cache.
    pub cache_read: i64,
    /// Written to cache.
    pub cache_write: i64,
}

/// The events of one kind and name.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// How many there are.
    pub count: i64,
    /// When the newest was captured.
    pub newest: DateTime<Utc>,
}

/// All of history's figures.
#[derive(Debug, Default)]
pub struct History {
    messages: i64,
    replies: HashMap<ReplyKey, Reply>,
    /// Each reply key's largest output tokens, among rows with a usage.
    output: HashMap<String, i64>,
    events: i64,
    kinds: HashMap<(String, Option<String>), Kind>,
    /// When each event of the last [`RECENT_SECS`] was captured, in the
    /// order they were read.
    recent: VecDeque<DateTime<Utc>>,
    /// The message rows of each role.
    roles: HashMap<String, i64>,
    /// The newest [`LIFECYCLE_HELD`] events of a module's life, in the
    /// order they were read.
    lifecycle: VecDeque<Lifecycle>,
}

/// The newest module lifecycle events held for per-module health (#367).
/// A working instance emits a few hundred a day; this covers days.
pub const LIFECYCLE_HELD: usize = 3000; // skill-allow: §9-const — aggregation page bound

/// The kinds of event a module's life is made of.
const LIFECYCLE_KINDS: [&str; 9] = [
    "module_starting",
    "module_started",
    "module_active",
    "module_stopped",
    "module_failed",
    "module_start_failed",
    "module_start_abandoned",
    "module_disabled",
    "module_provisioned",
];

/// One event of a module's life.
#[derive(Clone, Debug)]
pub struct Lifecycle {
    /// The module.
    pub name: String,
    /// What happened to it.
    pub event: String,
    /// The error a failure carries.
    pub error: Option<String>,
    /// What a start cost, in milliseconds; `0` where the event states none.
    pub startup_ms: i64,
    /// When it was captured.
    pub at: DateTime<Utc>,
}

impl History {
    /// Fold one message row in: its `agent`, `model`, reply key `k`, its
    /// times, and its usage as Claude (`cu`) or Gemini (`gu`) states it.
    pub(crate) fn message(&mut self, o: &Object) {
        self.messages += 1;
        if let Some(role) = text(o.get("role")) {
            *self.roles.entry(role).or_insert(0) += 1;
        }
        let usage = crate::stats::usage_of(o.get("cu").and_then(obj), o.get("gu").and_then(obj));
        let key = key_of(o).unwrap_or_default();
        if let Some(u) = usage {
            let largest = self.output.entry(key.clone()).or_insert(u.out);
            *largest = (*largest).max(u.out);
        }
        // A row with no usage folds to zeros and still is a message.
        let u = usage.unwrap_or_default();
        let Some(at) = time_of(o, "emitted_at").or_else(|| time_of(o, "valid_from")) else { return };
        let row = Reply { at, input: u.input, output: u.out, cache_read: u.cache_read, cache_write: u.cache_write };
        self.replies
            .entry((record(o.get("agent")), text(o.get("model")), key))
            .and_modify(|r| {
                r.at = r.at.min(row.at);
                r.input = r.input.max(row.input);
                r.output = r.output.max(row.output);
                r.cache_read = r.cache_read.max(row.cache_read);
                r.cache_write = r.cache_write.max(row.cache_write);
            })
            .or_insert(row);
    }

    /// Fold one event row in: its `kind`, its `name` and when it was
    /// captured.
    pub(crate) fn event(&mut self, o: &Object) {
        self.events += 1;
        let (Some(kind), Some(at)) = (text(o.get("kind")), time_of(o, "valid_from")) else { return };
        self.kinds
            .entry((kind, text(o.get("name"))))
            .and_modify(|k| {
                k.count += 1;
                k.newest = k.newest.max(at);
            })
            .or_insert(Kind { count: 1, newest: at });
        if let (true, Some(name)) = (LIFECYCLE_KINDS.contains(&kind_of(o)), text(o.get("name"))) {
            let startup_ms = match o.get("startup_ms") {
                Some(Value::Number(n)) => n.to_int().unwrap_or(0),
                _ => 0,
            };
            self.lifecycle.push_back(Lifecycle {
                name,
                event: kind_of(o).to_string(),
                error: text(o.get("error")),
                startup_ms,
                at,
            });
            if self.lifecycle.len() > LIFECYCLE_HELD {
                self.lifecycle.pop_front();
            }
        }
        let edge = Utc::now() - TimeDelta::seconds(RECENT_SECS);
        if at > edge {
            self.recent.push_back(at);
        }
        while self.recent.front().is_some_and(|t| *t <= edge) {
            self.recent.pop_front();
        }
    }

    /// Every message row.
    #[must_use]
    pub fn messages(&self) -> i64 {
        self.messages
    }

    /// Every event row.
    #[must_use]
    pub fn events(&self) -> i64 {
        self.events
    }

    /// Every reply's output tokens, a reply counted once.
    #[must_use]
    pub fn output_tokens(&self) -> i64 {
        self.output.values().sum()
    }

    /// The message rows of each role, the most first.
    #[must_use]
    pub fn roles(&self) -> Vec<(String, i64)> {
        let mut roles: Vec<(String, i64)> = self.roles.iter().map(|(role, n)| (role.clone(), *n)).collect();
        roles.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        roles
    }

    /// The newest [`LIFECYCLE_HELD`] events of a module's life, newest
    /// first.
    #[must_use]
    pub fn lifecycle(&self) -> Vec<Lifecycle> {
        let mut events: Vec<Lifecycle> = self.lifecycle.iter().cloned().collect();
        events.sort_by_key(|e| std::cmp::Reverse(e.at));
        events
    }

    /// Every reply, with the agent and the model its rows name.
    pub fn replies(&self) -> impl Iterator<Item = (Option<&str>, Option<&str>, &Reply)> {
        self.replies.iter().map(|((agent, model, _), reply)| (agent.as_deref(), model.as_deref(), reply))
    }

    /// The events of each kind and name.
    pub fn kinds(&self) -> impl Iterator<Item = (&str, Option<&str>, &Kind)> {
        self.kinds.iter().map(|((kind, name), k)| (kind.as_str(), name.as_deref(), k))
    }

    /// The events captured after `cut`, which is no further back than
    /// [`RECENT_SECS`].
    #[must_use]
    pub fn events_since(&self, cut: DateTime<Utc>) -> i64 {
        self.recent.iter().filter(|t| **t > cut).count() as i64
    }
}

/// An event row's kind, empty where it states none.
fn kind_of(o: &Object) -> &str {
    match o.get("kind") {
        Some(Value::String(s)) => s.as_str(),
        _ => "",
    }
}

/// A text as the row states it, the empty one too.
fn text(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn record(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::RecordId(id)) => Some(superx_ops::record_uuid(id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use superx_kernel::message::json_to_object;

    fn row(json: serde_json::Value, at: DateTime<Utc>) -> Object {
        let mut o = json_to_object(&json);
        o.insert("valid_from".to_string(), Value::Datetime(at.into()));
        o
    }

    /// A reply's rows repeat its usage: it counts once, with the largest of
    /// each counter, and a row with no usage is a message and a reply of
    /// zeros.
    #[test]
    fn a_reply_is_folded_from_its_rows() {
        let now = Utc::now();
        let mut h = History::default();
        let usage = |out: i64| serde_json::json!({"k": "msg_1", "model": "m", "cu": {"input_tokens": 7, "output_tokens": out}});
        h.message(&row(usage(3), now));
        h.message(&row(usage(9), now - TimeDelta::seconds(5)));
        h.message(&row(serde_json::json!({"k": "line_2"}), now));
        assert_eq!(h.messages(), 3);
        assert_eq!(h.output_tokens(), 9, "the reply's largest, once");
        let mut replies: Vec<_> = h.replies().map(|(_, model, r)| (model, r.input, r.output, r.at)).collect();
        replies.sort();
        assert_eq!(replies, [(None, 0, 0, now), (Some("m"), 7, 9, now - TimeDelta::seconds(5))]);
    }

    /// Events are counted by kind and name; the last hour's are the ones
    /// captured within it.
    #[test]
    fn events_are_counted_by_kind_and_the_last_hour_is_kept() {
        let now = Utc::now();
        let mut h = History::default();
        let event = |name: &str| serde_json::json!({"kind": "module_failed", "name": name});
        h.event(&row(event("ui"), now - TimeDelta::seconds(2 * RECENT_SECS)));
        h.event(&row(event("ui"), now - TimeDelta::seconds(60)));
        h.event(&row(event("recon"), now));
        assert_eq!(h.events(), 3);
        let mut kinds: Vec<_> = h.kinds().map(|(kind, name, k)| (kind, name, k.count, k.newest)).collect();
        kinds.sort();
        assert_eq!(
            kinds,
            [("module_failed", Some("recon"), 1, now), ("module_failed", Some("ui"), 2, now - TimeDelta::seconds(60))]
        );
        assert_eq!(h.events_since(now - TimeDelta::seconds(RECENT_SECS)), 2);
        assert_eq!(h.events_since(now - TimeDelta::seconds(30)), 1);
    }
}
