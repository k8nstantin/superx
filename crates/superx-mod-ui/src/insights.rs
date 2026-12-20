//! Deep statistics (issue #237) — the data the OS gathers but nothing
//! ever read: the four token counters, model names, the per-agent link
//! on every message, the telemetry kind mix, module startup cost.
//!
//! All of history is folded from [`crate::history::History`], which the
//! sessions tally fills as it reads each row once (#587): aggregated in
//! the engine, each figure was a pass over a whole table at every poll.
//! Pure SELECT — readers never mutate the stream they observe.

use std::collections::HashMap;

use superx_kernel::types::{Object, Value};
use superx_kernel::{Kernel, Result};

use crate::api::{
    AgentSplit, HeatCell, InsightsSummary, ModuleHealth, NameCount, TimeCount, TokenTotals, TableStat,
};

/// Newest module lifecycle events scanned for per-module health (#367).
/// A working instance emits a few hundred a day; this covers days.
const HEALTH_SCAN: u32 = 3000; // skill-allow: §9-const — aggregation page bound

/// What the module-health lamp calls recent.
const HEALTH_RECENT_SECS: i64 = 86_400; // skill-allow: §9-const — display window for the module-health lamp

/// The lifecycle events a module emits, newest first, with the error
/// text a failure carries. `payload.error` is NONE on every other
/// event, and NONE is simply not a string.
const HEALTH_QUERY: &str = "SELECT payload.name AS name, lifecycle_event AS event,
        payload.error AS error, payload.startup_duration_ms AS startup_ms, valid_from
     FROM telemetry_stream
     WHERE lifecycle_event IN ['module_starting', 'module_started', 'module_active',
        'module_stopped', 'module_failed', 'module_start_failed', 'module_start_abandoned',
        'module_disabled', 'module_provisioned']
     ORDER BY valid_from DESC LIMIT $limit";

fn is_failure(event: &str) -> bool {
    matches!(event, "module_failed" | "module_start_failed" | "module_start_abandoned")
}

fn obj(v: &Value) -> Option<&Object> {
    match v {
        Value::Object(o) => Some(o),
        _ => None,
    }
}

fn get_str<'a>(o: &'a Object, key: &str) -> Option<&'a str> {
    match o.get(key) {
        Some(Value::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn get_int(o: &Object, key: &str) -> i64 {
    match o.get(key) {
        Some(Value::Number(n)) => n.to_int().unwrap_or(0),
        _ => 0,
    }
}

/// Rows sampled per table to measure an average row (#398).
const SIZE_SAMPLE: usize = 64; // skill-allow: §9-const — read-path bound, not a policy tunable

/// What the substrate holds, table by table (#398).
///
/// SurrealDB reports no storage size and the kernel does not hand a
/// module the datastore path, so this measures the DATA instead of the
/// files: every table is counted, a sample of its rows is serialised,
/// and the average row is multiplied by the count. RocksDB compresses
/// what it writes, so the on-disk figure will be smaller — this is
/// what the rows weigh, which is the question a row count raises.
///
/// `counted` holds the rows of the tables already counted as they were
/// read (#587): counting `message` and `telemetry_stream` again is a pass
/// over each.
async fn table_stats(kernel: &Kernel, counted: &HashMap<&'static str, i64>) -> Result<Vec<TableStat>> {
    // The table list comes from the engine, so a module's own tables
    // are counted without this knowing their names.
    let info: Vec<Value> =
        crate::answered("table list", || async { Ok(kernel.db().query("INFO FOR DB").await?.take(0)?) }).await?;
    let mut names: Vec<String> = info
        .first()
        .and_then(obj)
        .and_then(|o| o.get("tables"))
        .and_then(obj)
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default();
    names.sort_unstable();

    let mut out = Vec::new();
    for name in names {
        // The name comes from the engine's own catalogue, never from a
        // request, so it cannot carry anything but a table name.
        let rows = match counted.get(name.as_str()) {
            Some(rows) => *rows,
            None => {
                let count: Vec<Value> = crate::answered("table rows", || async {
                    Ok(kernel.db().query(format!("SELECT count() AS c FROM {name} GROUP ALL")).await?.take(0)?)
                })
                .await?;
                count.first().and_then(obj).map(|o| get_int(o, "c")).unwrap_or(0)
            }
        };
        if rows == 0 {
            out.push(TableStat { name, rows: 0, bytes_est: 0, avg_row_bytes: 0, sampled: 0 });
            continue;
        }
        let sample: Vec<Value> = crate::answered("table sample", || async {
            Ok(kernel.db().query(format!("SELECT * FROM {name} LIMIT {SIZE_SAMPLE}")).await?.take(0)?)
        })
        .await?;
        let measured: Vec<usize> = sample
            .iter()
            .filter_map(|r| serde_json::to_string(r).ok().map(|s| s.len()))
            .collect();
        let avg = if measured.is_empty() {
            0
        } else {
            (measured.iter().sum::<usize>() / measured.len()) as i64
        };
        out.push(TableStat {
            name,
            rows,
            bytes_est: avg.saturating_mul(rows),
            avg_row_bytes: avg,
            sampled: measured.len() as i64,
        });
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.bytes_est));
    Ok(out)
}

/// Everything the Status page's deep panels need, on the UTC clock.
///
/// # Errors
///
/// [`superx_kernel::KernelError::Db`] for engine errors.
pub async fn insights_summary(kernel: &Kernel) -> Result<InsightsSummary> {
    insights_summary_on(kernel, chrono::Offset::fix(&chrono::Utc)).await
}

/// [`insights_summary`] with its days and hours on the viewer's `clock`
/// (#415 review), as the Status page's own charts are. Reads all of history
/// for this one answer; the server answers from the tally it keeps, with
/// [`fold`] and [`insights_from`].
///
/// # Errors
///
/// [`superx_kernel::KernelError::Db`] for engine errors.
pub async fn insights_summary_on(kernel: &Kernel, clock: chrono::FixedOffset) -> Result<InsightsSummary> {
    let mut tally = crate::tally::Tally::default();
    tally.refresh(kernel).await?;
    insights_from(kernel, fold(whole(&tally)?, clock)).await
}

/// The history of a tally that has just read all of it.
fn whole(tally: &crate::tally::Tally) -> Result<&crate::history::History> {
    tally.history().ok_or_else(|| superx_kernel::KernelError::Module("history was not read to its end".to_string()))
}

/// What all of history folds to on one clock: every figure of the deep
/// panels that was a pass over a whole table (#587).
#[derive(Debug)]
pub struct Folded {
    events_per_day: Vec<TimeCount>,
    hour_weekday: Vec<HeatCell>,
    tokens: TokenTotals,
    models: Vec<NameCount>,
    /// Each agent's replies and their output tokens, by the agent's uuid;
    /// `None` for the replies no agent is named on.
    agents: Vec<(Option<String>, i64, i64)>,
    event_kinds: Vec<NameCount>,
    /// How often each module ever failed.
    failures_total: HashMap<String, i64>,
    last_event_at: Option<chrono::DateTime<chrono::Utc>>,
    events_last_hour: i64,
    /// The rows of the tables the tally reads whole.
    rows: HashMap<&'static str, i64>,
}

/// Fold all of history onto the viewer's `clock`.
///
/// The calendar, the week's rhythm, the token totals, the models and the
/// agents all count REPLIES (#409, #415 review). A reply's lines share its
/// key, its agent and its model; Claude Code repeats a reply's usage on
/// every line, and Gemini re-emits a record as it streams, so each counter
/// keeps its reply's largest value. Gemini's `input` includes what it read
/// from cache, and its `output` excludes its `thoughts` — both adjusted to
/// read like Claude's. A row with no usage folds to zeros and still counts
/// as a message.
///
/// By the AGENT'S clock, not ours: `emitted_at` is the source's own
/// timestamp, `valid_from` merely when capture first saw the row, and
/// bucketing on the latter draws the ingest run (#239) — shifted by the
/// viewer's offset from UTC, so the days and hours are the viewer's.
#[must_use]
pub fn fold(history: &crate::history::History, clock: chrono::FixedOffset) -> Folded {
    use chrono::{Datelike as _, Timelike as _};
    let shift = chrono::Duration::seconds(i64::from(clock.local_minus_utc()));
    let mut days: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut cells: std::collections::BTreeMap<(i64, i64), i64> = std::collections::BTreeMap::new();
    let mut tokens = TokenTotals { input: 0, output: 0, cache_read: 0, cache_write: 0 };
    let mut by_model: HashMap<&str, i64> = HashMap::new();
    let mut by_agent: HashMap<Option<&str>, (i64, i64)> = HashMap::new();
    for (agent, model, reply) in history.replies() {
        let at = reply.at + shift;
        *days.entry(at.format("%Y-%m-%d").to_string()).or_insert(0) += 1;
        // The week's rhythm: Monday is 1, as the engine's `time::wday` is.
        *cells.entry((i64::from(at.hour()), i64::from(at.weekday().number_from_monday()))).or_insert(0) += 1;
        tokens.input += reply.input;
        tokens.output += reply.output;
        tokens.cache_read += reply.cache_read;
        tokens.cache_write += reply.cache_write;
        // Replies, not lines (#409): a model that thinks and calls tools in
        // one reply writes more lines per reply, so counting lines tilted
        // the split toward it. `<synthetic>` is the runtime's own marker,
        // not a model (#367).
        if let Some(model) = model.filter(|m| !m.starts_with('<')) {
            *by_model.entry(model).or_insert(0) += 1;
        }
        // Replies, once each, as every "messages" on the page (#415
        // review): counted in rows, Claude's three lines a reply
        // out-weighed Gemini's one record in "who did the work".
        let of = by_agent.entry(agent).or_insert((0, 0));
        of.0 += 1;
        of.1 += reply.output;
    }
    let mut models: Vec<NameCount> =
        by_model.into_iter().map(|(name, value)| NameCount { name: name.to_string(), value }).collect();
    models.sort_by(|a, b| b.value.cmp(&a.value).then(a.name.cmp(&b.name)));

    // What capture spends itself on, whether it is alive, how busy the last
    // hour was and how often each module ever failed.
    let mut kinds: HashMap<&str, i64> = HashMap::new();
    let mut failures_total: HashMap<String, i64> = HashMap::new();
    let mut last_event_at = None;
    for (kind, name, k) in history.kinds() {
        *kinds.entry(kind).or_insert(0) += k.count;
        last_event_at = Some(last_event_at.map_or(k.newest, |t: chrono::DateTime<chrono::Utc>| t.max(k.newest)));
        if is_failure(kind) {
            if let Some(name) = name {
                *failures_total.entry(name.to_string()).or_insert(0) += k.count;
            }
        }
    }
    let mut event_kinds: Vec<NameCount> =
        kinds.into_iter().map(|(name, value)| NameCount { name: name.to_string(), value }).collect();
    event_kinds.sort_by(|a, b| b.value.cmp(&a.value).then(a.name.cmp(&b.name)));
    let cutoff = chrono::Utc::now() - chrono::Duration::seconds(crate::history::RECENT_SECS);

    Folded {
        events_per_day: days.into_iter().map(|(t, value)| TimeCount { t, value }).collect(),
        hour_weekday: cells.into_iter().map(|((hour, weekday), value)| HeatCell { hour, weekday, value }).collect(),
        tokens,
        models,
        agents: by_agent.into_iter().map(|(agent, (n, out))| (agent.map(str::to_string), n, out)).collect(),
        event_kinds,
        failures_total,
        last_event_at,
        events_last_hour: history.events_since(cutoff),
        rows: HashMap::from([("message", history.messages()), ("telemetry_stream", history.events())]),
    }
}

/// Everything the Status page's deep panels need: all of history as
/// `folded` holds it, and the few bounded reads beside it.
///
/// # Errors
///
/// [`superx_kernel::KernelError::Db`] for engine errors.
pub async fn insights_from(kernel: &Kernel, folded: Folded) -> Result<InsightsSummary> {
    let Folded {
        events_per_day,
        hour_weekday,
        tokens,
        models,
        agents,
        event_kinds,
        failures_total,
        last_event_at: last_event_at_dt,
        events_last_hour,
        rows,
    } = folded;

    // ── per agent: message.agent is indexed and, until now, unread ──
    let mut agent_name: HashMap<String, String> = HashMap::new();
    for a in crate::answered("agents", || kernel.list_named_entities("node_agent", "attr_agent_descriptor")).await? {
        let name = match &a.payload {
            Value::Object(o) => get_str(o, "name").unwrap_or("?").to_string(),
            _ => "?".to_string(),
        };
        agent_name.insert(superx_ops::record_uuid(&a.entity_id), name);
    }
    let mut per_agent: Vec<AgentSplit> = agents
        .into_iter()
        .map(|(agent, messages, output_tokens)| AgentSplit {
            name: agent.and_then(|a| agent_name.get(&a).cloned()).unwrap_or_else(|| "unattributed".into()),
            messages,
            output_tokens,
        })
        .collect();
    per_agent.sort_by(|a, b| b.messages.cmp(&a.messages).then(a.name.cmp(&b.name)));

    let now = chrono::Utc::now();

    // ── is capture alive? ───────────────────────────────────────────
    let last_event_secs = last_event_at_dt.map(|d| (now - d).num_seconds().max(0));
    let last_event_at = last_event_at_dt.map(|d| d.to_rfc3339());

    // ── module health and startup cost: what happened to each (#367) ─
    let recent_cut = now - chrono::Duration::seconds(HEALTH_RECENT_SECS);
    let mut health: Vec<ModuleHealth> = Vec::new();
    let mut module_startup: Vec<NameCount> = Vec::new();
    let lifecycle: Vec<Value> = crate::answered("module health", || async move {
        Ok(kernel.db().query(HEALTH_QUERY).bind(("limit", HEALTH_SCAN)).await?.take(0)?)
    })
    .await?;
    for row in lifecycle.iter().filter_map(obj) {
        let (Some(name), Some(event)) = (get_str(row, "name"), get_str(row, "event")) else {
            continue;
        };
        let at = match row.get("valid_from") {
            Some(Value::Datetime(d)) => **d,
            _ => continue,
        };
        // Newest-first: a module's first `module_active` is its latest
        // boot's startup cost.
        if event == "module_active" && !module_startup.iter().any(|s| s.name == name) {
            module_startup.push(NameCount { name: name.to_string(), value: get_int(row, "startup_ms") });
        }
        let idx = match health.iter().position(|h| h.name == name) {
            Some(i) => i,
            None => {
                // Newest-first: the first sighting is the newest event.
                health.push(ModuleHealth {
                    name: name.to_string(),
                    last_event: event.to_string(),
                    last_event_secs: (now - at).num_seconds().max(0),
                    last_event_at: Some(at.to_rfc3339()),
                    failures_recent: 0,
                    failures_total: 0,
                    last_error: None,
                    last_error_at: None,
                });
                health.len() - 1
            }
        };
        if is_failure(event) {
            if at > recent_cut {
                health[idx].failures_recent += 1;
            }
            if health[idx].last_error.is_none() {
                if let Some(error) = get_str(row, "error") {
                    health[idx].last_error = Some(error.to_string());
                    health[idx].last_error_at = Some(at.to_rfc3339());
                }
            }
        }
    }
    module_startup.sort_by_key(|s| std::cmp::Reverse(s.value));
    for (name, total) in failures_total {
        match health.iter_mut().find(|h| h.name == name) {
            Some(h) => h.failures_total = total,
            // Failed beyond the scan and never seen since: still a
            // module with a history worth showing.
            None => health.push(ModuleHealth {
                name,
                last_event: String::new(),
                last_event_secs: -1,
                last_event_at: None,
                failures_recent: 0,
                failures_total: total,
                last_error: None,
                last_error_at: None,
            }),
        }
    }
    health.sort_by(|a, b| {
        b.failures_recent
            .cmp(&a.failures_recent)
            .then(b.failures_total.cmp(&a.failures_total))
            .then(a.name.cmp(&b.name))
    });
    let module_health = health;

    // What the substrate holds (#398).
    let tables = table_stats(kernel, &rows).await?;
    let db_rows_total = tables.iter().map(|t| t.rows).sum();
    let db_bytes_est = tables.iter().map(|t| t.bytes_est).sum();

    Ok(InsightsSummary {
        computed_at: chrono::Utc::now().to_rfc3339(),
        events_per_day,
        hour_weekday,
        tokens,
        models,
        per_agent,
        event_kinds,
        module_startup,
        last_event_secs,
        last_event_at,
        events_last_hour,
        module_health,
        tables,
        db_rows_total,
        db_bytes_est,
    })
}
