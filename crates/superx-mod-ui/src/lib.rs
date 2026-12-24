//! `superx-mod-ui` — the UI module, its own executable, `superx-ui`
//! (#621), beside the `superx` daemon and independent of it.
//!
//! A web dashboard on `127.0.0.1:<attr_ui_port>` (substrate parameter on
//! this module's registry entity). It is in no kernel list and no crate
//! depends on it: a hang or a crash in it cannot reach the daemon.
//!
//! - [`serve`] starts the server; [`cli`] is `superx-ui url | mainline`;
//! - [`process`] is the running process, [`daemon`] starting and stopping
//!   it from outside, [`instance`] the instance it belongs to;
//! - everything rendered is read through kernel verbs or `superx-ops`
//!   runners.

use superx_kernel::types::Value;
use superx_kernel::{Kernel, KernelError, KernelModuleDescriptor, NodeKind, Result};

pub mod activity;
pub mod checkout;
pub mod compare;
pub mod completeness;
pub mod daemon;
pub mod export;
pub mod api;
pub mod fault;
mod grams;
mod keeper;
pub mod history;
pub mod insights;
pub mod instance;
pub mod landed;
pub mod models;
mod newrows;
mod parsed;
mod parts;
pub mod process;
mod reads;
pub mod search;
mod server;
pub mod reach;
mod span;
pub mod status;
pub mod stop;
pub mod stats;
pub mod tally;
pub mod tasks;
pub mod thrown;
pub mod words;

pub const MODULE_NAME: &str = "ui";

/// Port parameter on the ui module's registry entity.
pub const PORT_PARAM: &str = "attr_ui_port";

/// Default port when the parameter is unset.
pub const DEFAULT_PORT: u16 = 5150; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// The UI module's own schema (command history, preferences) —
/// provisioned into `superx/ui` by `superx modules provision ui`.
pub const SCHEMA_DDL: &str = include_str!("../schema/ui.surql");

/// The executable's name, as the system reports a running one.
pub const EXE_NAME: &str = "superx-ui";

/// The UI's entry in the OS's registry: the name and the kind the linked
/// module registered under, so the entity and every parameter on it are
/// the ones the instance already holds.
#[must_use]
pub fn descriptor() -> KernelModuleDescriptor {
    KernelModuleDescriptor {
        name: MODULE_NAME,
        version: env!("CARGO_PKG_VERSION"),
        kind: NodeKind::KernelModule,
        depends_on: &[],
        required_metamodel: &[],
    }
}

/// A parameter on the ui module's registry entity, read with the timeout
/// and retry every other substrate read has (#430). The two kernel verbs
/// were read bare, and a lost reply here held every request that resolves
/// a parameter until the read budget cut it off.
pub(crate) async fn module_parameter(kernel: &Kernel, param: &str) -> Option<Value> {
    let entity = answered("ui module", || kernel.find_module_by_name(NodeKind::KernelModule, MODULE_NAME))
        .await
        .ok()
        .flatten()?;
    answered("ui module parameter", || kernel.get_parameter(entity.clone(), param))
        .await
        .ok()
        .flatten()
}

/// Resolve the UI port: parameter on the module entity, else default.
pub async fn resolved_port(kernel: &Kernel) -> u16 {
    match module_parameter(kernel, PORT_PARAM).await {
        Some(Value::Number(n)) => n
            .to_int()
            .and_then(|i| u16::try_from(i).ok())
            .filter(|&p| p > 0)
            .unwrap_or(DEFAULT_PORT),
        _ => DEFAULT_PORT,
    }
}

/// The UI's URL for this instance.
pub async fn resolved_url(kernel: &Kernel) -> String {
    format!("http://127.0.0.1:{}", resolved_port(kernel).await)
}

/// Context-window size parameter (tokens) on the ui module's registry
/// entity — the denominator of the Sessions list's context bar
/// (issue #202).
pub const CONTEXT_WINDOW_PARAM: &str = "attr_ui_context_window_tokens";

/// Default context window when the parameter is unset.
pub const DEFAULT_CONTEXT_WINDOW: i64 = 1_000_000; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// Raw-message window for the Status page's stats walk (issue #228).
pub const STATS_WINDOW_PARAM: &str = "attr_ui_stats_window_messages";

/// Default stats window when the parameter is unset.
pub const DEFAULT_STATS_WINDOW: u32 = 500; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// Resolve the stats window: parameter on the module entity, else
/// default.
pub async fn resolved_stats_window(kernel: &Kernel) -> u32 {
    match module_parameter(kernel, STATS_WINDOW_PARAM).await {
        Some(Value::Number(n)) => n
            .to_int()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_STATS_WINDOW),
        _ => DEFAULT_STATS_WINDOW,
    }
}

/// The range the cockpit lands on (#367) — a parameter on the ui
/// module's registry entity. The newest-500 window is about two hours
/// at a working instance's rate and lands every quality instrument on
/// zero, so the landing view is a decision, and decisions live in the
/// substrate.
pub const DEFAULT_RANGE_PARAM: &str = "attr_ui_default_range";

/// How long a computed answer may be served again (#390). The long
/// ranges walk twenty thousand rows and ask every repository what
/// landed; the page polls every fifteen seconds, and between two polls
/// the answer barely moves. Seconds; `0` disables the cache entirely.
pub const CACHE_SECS_PARAM: &str = "attr_ui_cache_secs";

/// Fallback when the parameter is unset.
pub const DEFAULT_CACHE_SECS: u64 = 20; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// How long one API request may take before it is answered as a failure
/// (#415 QA). Every read awaits the substrate without a bound: a reply
/// that never came held the 24h range at "reading…" for minutes, the
/// panels still showing the last range's figures and nothing saying so.
/// The slowest bounded read, `all`, takes about 15 s uncached. The model
/// comparison is not bounded: it takes as long as its git walk needs.
/// Seconds, read when the server starts; `0` lifts the bound.
pub const READ_TIMEOUT_SECS_PARAM: &str = "attr_ui_read_timeout_secs";

/// Fallback when the parameter is unset.
pub const DEFAULT_READ_TIMEOUT_SECS: u64 = 120; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// How long the search words rest between two pages while everything
/// captured is noted after a start (#606): capture writes to the same
/// database. Milliseconds, read when the module starts; `0` is no rest.
pub const SEARCH_PAUSE_MS_PARAM: &str = "attr_ui_search_pause_ms";

/// Fallback when the parameter is unset or is no whole number.
pub const DEFAULT_SEARCH_PAUSE_MS: u64 = 50; // skill-allow: §9-const — bootstrap fallback, param-overridable

/// Resolve the search words' rest. A value of the wrong shape is named in
/// the log, and the fallback runs.
pub(crate) async fn resolved_search_pause(kernel: &Kernel) -> std::time::Duration {
    let set = module_parameter(kernel, SEARCH_PAUSE_MS_PARAM).await;
    let ms = pause_ms(set.as_ref()).unwrap_or_else(|| {
        tracing::warn!(
            target: "ui", parameter = SEARCH_PAUSE_MS_PARAM, runs_on = DEFAULT_SEARCH_PAUSE_MS,
            "a parameter was refused: it is no whole number of milliseconds"
        );
        DEFAULT_SEARCH_PAUSE_MS
    });
    std::time::Duration::from_millis(ms)
}

/// The rest a parameter's value asks for, the fallback when it is unset;
/// `None` when the value is of the wrong shape.
fn pause_ms(set: Option<&Value>) -> Option<u64> {
    match set {
        None => Some(DEFAULT_SEARCH_PAUSE_MS),
        Some(Value::Number(n)) => n.to_int().and_then(|ms| u64::try_from(ms).ok()),
        Some(_) => None,
    }
}

/// Fallback when the parameter is unset or names no known range.
pub const DEFAULT_RANGE: &str = "24h";

/// Every range the stats API accepts. `window` is the newest-N read;
/// the rest are rolling time bounds; `all` is unbounded and row-capped.
pub const RANGES: [&str; 7] = ["window", "1h", "6h", "24h", "7d", "30d", "all"];

/// Resolve the landing range: parameter on the module entity when it
/// names a known range, else the fallback.
pub async fn resolved_default_range(kernel: &Kernel) -> String {
    match module_parameter(kernel, DEFAULT_RANGE_PARAM).await {
        Some(Value::String(r)) if RANGES.contains(&r.as_str()) => r,
        _ => DEFAULT_RANGE.to_string(),
    }
}

/// How long a complete transcript line may wait unread before the page
/// calls capture behind (#489).
pub async fn resolved_stall_secs(kernel: &Kernel) -> u64 {
    resolved_secs(kernel, completeness::STALL_SECS_PARAM, completeness::DEFAULT_STALL_SECS).await
}

/// How recently a transcript must have changed for the completeness check
/// to watch it (#489).
pub async fn resolved_watch_secs(kernel: &Kernel) -> u64 {
    resolved_secs(kernel, completeness::WATCH_SECS_PARAM, completeness::DEFAULT_WATCH_SECS).await
}

/// Resolve how long an answer may be reused, in seconds.
pub async fn resolved_cache_secs(kernel: &Kernel) -> u64 {
    resolved_secs(kernel, CACHE_SECS_PARAM, DEFAULT_CACHE_SECS).await
}

/// How long one substrate query may go unanswered before it is asked once
/// more, in milliseconds; `0` is no bound. The server sets it at start to a
/// quarter of the read budget, so a lost reply and its retry still answer
/// inside the budget. A reply that never came held a range at "reading…"
/// for minutes (#415 QA): the kernel's client waits forever, and the
/// kernel is not this module's to change.
static QUERY_TIMEOUT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn set_query_timeout(budget: Option<std::time::Duration>) {
    let ms = budget.map_or(0, |b| u64::try_from((b / 4).as_millis()).unwrap_or(u64::MAX));
    QUERY_TIMEOUT_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
}

/// One substrate read, asked once more if no answer comes in time; a miss
/// is logged, so a hang leaves a trace. `ask` builds the query afresh each
/// time. Reads only: a write asked twice could land twice.
pub(crate) async fn answered<T, F, Fut>(what: &str, ask: F) -> Result<T>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    answered_within(query_timeout(), what, ask).await
}

/// How long one substrate query may go unanswered; `None` is no bound.
pub(crate) fn query_timeout() -> Option<std::time::Duration> {
    let ms = QUERY_TIMEOUT_MS.load(std::sync::atomic::Ordering::Relaxed);
    (ms > 0).then(|| std::time::Duration::from_millis(ms))
}

/// [`answered`], with a limit of its own.
pub(crate) async fn answered_within<T, F, Fut>(limit: Option<std::time::Duration>, what: &str, ask: F) -> Result<T>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let Some(limit) = limit else { return ask().await };
    for attempt in 1..=2u8 {
        if let Ok(answer) = tokio::time::timeout(limit, ask()).await {
            return answer;
        }
        tracing::warn!(target: "ui", query = what, attempt, limit = ?limit, "substrate query got no answer");
    }
    Err(KernelError::Module(format!("{what}: the substrate did not answer within {limit:?}, twice")))
}

/// Resolve how long one request may take, in seconds; `0` is no bound.
pub async fn resolved_read_timeout_secs(kernel: &Kernel) -> u64 {
    resolved_secs(kernel, READ_TIMEOUT_SECS_PARAM, DEFAULT_READ_TIMEOUT_SECS).await
}

/// A count of seconds on the module entity: the parameter when it is a
/// whole number of zero or more, else the fallback.
async fn resolved_secs(kernel: &Kernel, param: &str, fallback: u64) -> u64 {
    match module_parameter(kernel, param).await {
        Some(Value::Number(n)) => n
            .to_int()
            .filter(|&v| v >= 0)
            .map_or(fallback, |v| v as u64),
        _ => fallback,
    }
}

/// The fewest characters a session's label shows (#426). A session id is
/// a UUIDv7, which opens with its millisecond clock: the first eight
/// characters move only every 65 seconds, so sessions registered together
/// shared them, and four rows of one table read `claude_code/01a08a9c`.
/// Thirteen carry the whole millisecond.
pub const SHORT_ID_MIN: usize = 13; // skill-allow: §9-const — render-layer label width

/// Each id's shortest prefix that no other id in `ids` shares, and never
/// shorter than [`SHORT_ID_MIN`] — git's rule for a commit — so a session
/// reads the same on every panel and no two sessions read alike.
pub fn short_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> std::collections::HashMap<String, String> {
    let mut ids: Vec<&str> = ids.into_iter().collect();
    ids.sort_unstable();
    ids.dedup();
    // Sorted, an id shares its longest prefix with a neighbour.
    let shared = |a: &str, b: &str| a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    ids.iter()
        .enumerate()
        .map(|(i, id)| {
            let before = i.checked_sub(1).map_or(0, |j| shared(ids[j], id));
            let after = ids.get(i + 1).map_or(0, |next| shared(id, next));
            let len = SHORT_ID_MIN.max(before.max(after) + 1);
            (id.to_string(), id.chars().take(len).collect())
        })
        .collect()
}

/// The ref each repository's work actually lands on, where it is not what
/// `origin/HEAD` says (#414): an object `{repository name: ref}` on the ui
/// module's registry entity — `{"gryphon-data-lake": "origin/sandbox"}`
/// for a repository whose default branch is a dormant placeholder.
pub const MAINLINE_REFS_PARAM: &str = "attr_ui_mainline_refs";

/// What `superx-ui`'s own commands take.
const CLI_USAGE: &str = "usage: superx-ui url | superx-ui mainline [<repo> <ref> | <repo> --unset]";

/// `superx-ui mainline`: the overrides in force; `<repo> <ref>` records
/// that `repo`'s work lands on `ref` — `origin/sandbox` where the host's
/// default branch is not where anything merges; `<repo> --unset` returns it
/// to `origin/HEAD`. The operator's decision, recorded in the substrate: no
/// rule in code can know it (#415 review).
async fn mainline_cli(kernel: &Kernel, args: &[String]) -> Result<String> {
    let mut refs = resolved_mainline_refs(kernel).await;
    let change = match args {
        [] => false,
        [repo, flag] if flag == "--unset" => refs.remove(repo).is_some(),
        [repo, r] if !r.starts_with('-') => refs.insert(repo.clone(), r.clone()).as_ref() != Some(r),
        _ => return Err(KernelError::Module(CLI_USAGE.into())),
    };
    if change {
        let Some(entity) = kernel.find_module_by_name(NodeKind::KernelModule, MODULE_NAME).await? else {
            return Err(KernelError::Module("the ui module is not registered on this instance".into()));
        };
        let mut map = superx_kernel::types::Object::new();
        for (repo, r) in &refs {
            map.insert(repo.clone(), Value::String(r.clone()));
        }
        kernel.set_parameter(entity, MAINLINE_REFS_PARAM, Value::Object(map)).await?;
    }
    let mut rows: Vec<(&String, &String)> = refs.iter().collect();
    rows.sort();
    Ok(if rows.is_empty() {
        "no main-line overrides: every repository reads origin/HEAD\n".to_string()
    } else {
        rows.iter().map(|(repo, r)| format!("{repo}\t{r}\n")).collect()
    })
}

/// Resolve the main-line overrides; none when the parameter is unset.
pub async fn resolved_mainline_refs(kernel: &Kernel) -> std::collections::HashMap<String, String> {
    match module_parameter(kernel, MAINLINE_REFS_PARAM).await {
        Some(Value::Object(o)) => o
            .iter()
            .filter_map(|(k, v)| match v {
                Value::String(r) if !r.is_empty() => Some((k.clone(), r.clone())),
                _ => None,
            })
            .collect(),
        _ => std::collections::HashMap::new(),
    }
}

/// Resolve the context-window size: parameter on the module entity,
/// else default.
pub async fn resolved_context_window(kernel: &Kernel) -> i64 {
    match module_parameter(kernel, CONTEXT_WINDOW_PARAM).await {
        Some(Value::Number(n)) => n
            .to_int()
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_CONTEXT_WINDOW),
        _ => DEFAULT_CONTEXT_WINDOW,
    }
}

/// A socket of its own for one part of the module, else `fallback`'s.
async fn own_socket(kernel: &Kernel, fallback: &Kernel, part: &str) -> Kernel {
    match kernel.fork().await {
        Ok(own) => own,
        Err(e) => {
            tracing::warn!(target: "ui", error = %e, part, "a part reads over another's socket: it could not open its own");
            fallback.clone()
        }
    }
}

/// Start serving: each part of the server on a socket of its own, the
/// server bound to the port the parameter says, and the telemetry line that
/// it started. Every part ends at `stop`; the task given back waits for
/// them all and is the caller's to wait for.
///
/// Its calls to the database: four forks, the port and the read time limit
/// by the module's entity (a lookup by name each, made once here and never
/// in a loop), and one telemetry row.
///
/// # Errors
///
/// The port cannot be bound, or the telemetry row cannot be written.
pub async fn serve(kernel: &Kernel, stop: stop::Stop) -> Result<tokio::task::JoinHandle<()>> {
    let port = resolved_port(kernel).await;
    // Each part reads over a socket of its own (#568, #570, #576): an
    // answer that waits or drops one holds none of the others, and never
    // capture's. The page's recomputes; the lamp, the status and the
    // parameters (a one-kilobyte answer waited 9.6 s behind a recompute);
    // the live events; and the sessions tally's keeper.
    let page = own_socket(kernel, kernel, "the page").await;
    let sockets = server::Sockets {
        live: own_socket(kernel, &page, "the lamp and the status").await,
        events: own_socket(kernel, &page, "the live events").await,
        tally: own_socket(kernel, &page, "the sessions tally").await,
        page,
    };
    let parts = server::spawn(sockets, port, stop).await?;
    let url = format!("http://127.0.0.1:{port}");
    tracing::info!(target: "ui", %url, "ui module serving");
    let mut payload = superx_kernel::types::Object::new();
    payload.insert("url".to_string(), Value::String(url));
    kernel
        .log_telemetry("ui_started", Value::Object(payload), None)
        .await?;
    Ok(parts)
}

/// `superx-ui url` — where the dashboard lives. `superx-ui mainline` —
/// the branch each repository's work lands on (#415 review).
///
/// # Errors
///
/// The usage line for arguments it does not take, or the substrate's
/// refusal of a change.
pub async fn cli(kernel: &Kernel, args: &[String]) -> Result<String> {
    match args.first().map(String::as_str) {
        Some("url") | None => Ok(format!("{}\n", resolved_url(kernel).await)),
        Some("mainline") => mainline_cli(kernel, &args[1..]).await,
        _ => Err(KernelError::Module(CLI_USAGE.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The search words' rest is what the parameter says, the fallback when
    /// it is unset, and a value of the wrong shape is refused.
    #[test]
    fn the_search_pause_is_a_whole_number_or_refused() {
        assert_eq!(pause_ms(None), Some(DEFAULT_SEARCH_PAUSE_MS));
        assert_eq!(pause_ms(Some(&Value::Number(0.into()))), Some(0));
        assert_eq!(pause_ms(Some(&Value::Number(200.into()))), Some(200));
        for wrong in [Value::Number((-1).into()), Value::String("50".to_string()), Value::Bool(true)] {
            assert_eq!(pause_ms(Some(&wrong)), None, "{wrong:?}");
        }
    }
}
