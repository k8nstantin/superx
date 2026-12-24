//! The capture loop (#368, #570): a pass that fails is tried again at
//! the next tick. On 2026-11-04 an answer that dropped the substrate's
//! socket failed capture's request in flight, and capture ended there
//! without a word; 44 minutes were captured only by a restart.
//!
//! The loop is the engine's, so the test runs it on a stand-in adapter
//! of its own, linked into this test binary alone: the kernel holds no
//! adapter since task 612.

mod common;

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use linkme::distributed_slice;
use superx_kernel::capture::{ensure_session, run_loop};
use superx_kernel::types::Value;
use superx_kernel::{
    AgentAdapter, DiscoveredSource, Kernel, KernelError, KernelModuleDescriptor, NodeKind, SourceRef, ADAPTERS,
};

/// The stand-in's name in the registry.
const ADAPTER_NAME: &str = "adapter_stand_in";

/// The agent the stand-in captures.
const AGENT_NAME: &str = "stand_in";

/// The folder the stand-in reads, on its registry entity. Unset, it has
/// no source: it never reads a folder the test did not give it.
const ROOT_PARAM: &str = "attr_stand_in_root";

/// An adapter for this test alone: every `.jsonl` file of its folder is
/// a session, named by the file's stem. It reads no file's content.
struct StandInAdapter;

#[distributed_slice(ADAPTERS)]
static STAND_IN: &'static (dyn AgentAdapter + Sync) = &StandInAdapter;

#[async_trait]
impl AgentAdapter for StandInAdapter {
    fn name(&self) -> &'static str {
        ADAPTER_NAME
    }

    fn agent_name(&self) -> &'static str {
        AGENT_NAME
    }

    async fn discover(&self, kernel: &Kernel) -> superx_kernel::Result<Vec<DiscoveredSource>> {
        let Some(entity) = kernel.find_module_by_name(NodeKind::Adapter, ADAPTER_NAME).await? else {
            return Ok(Vec::new());
        };
        match kernel.get_parameter(entity, ROOT_PARAM).await? {
            Some(Value::String(root)) => Ok(vec![DiscoveredSource { name: "root".to_string(), locator: root }]),
            _ => Ok(Vec::new()),
        }
    }

    async fn poll(&self, kernel: &Kernel, source: &SourceRef) -> superx_kernel::Result<u64> {
        let entries = fs::read_dir(&source.locator)
            .map_err(|e| KernelError::Module(format!("cannot read {}: {e}", source.locator)))?;
        let mut stems: Vec<String> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
            .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().to_string()))
            .collect();
        stems.sort();
        let mut seen = 0;
        for stem in &stems {
            ensure_session(kernel, &source.agent_id, AGENT_NAME, stem, &source.locator).await?;
            seen += 1;
        }
        Ok(seen)
    }
}

/// Register the stand-in and point it at `root`.
async fn stand_in_at(kernel: &Kernel, root: &Path) -> Result<(), Box<dyn Error>> {
    let adapter = kernel
        .register_module(&KernelModuleDescriptor {
            name: ADAPTER_NAME,
            version: env!("CARGO_PKG_VERSION"),
            kind: NodeKind::Adapter,
            depends_on: &[],
            required_metamodel: &[],
        })
        .await?;
    kernel.set_parameter(adapter, ROOT_PARAM, Value::String(root.to_string_lossy().to_string())).await?;
    Ok(())
}

const BEFORE: &str = concat!(
    r#"{"type":"user","message":{"role":"user","content":"before the outage"},"origin":{"kind":"human"},"#,
    r#""sessionId":"sess-before","timestamp":"2026-11-04T12:00:00.000Z","cwd":"/tmp/proj"}"#,
    "\n",
);

const LINE: &str = concat!(
    r#"{"type":"user","message":{"role":"user","content":"after the outage"},"origin":{"kind":"human"},"#,
    r#""sessionId":"sess-after","timestamp":"2026-11-04T13:00:00.000Z","cwd":"/tmp/proj"}"#,
    "\n",
);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_pass_is_tried_again_at_the_next_tick_and_capture_goes_on() -> Result<(), Box<dyn Error>> {
    // One kernel, shared, never cloned: a clone of the client opens a
    // session of its own, and the outage below must reach the loop's.
    let kernel = std::sync::Arc::new(common::fresh_seeded_kernel().await?);
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    fs::create_dir_all(&project)?;
    stand_in_at(&kernel, &project).await?;

    let (stop, stopped) = tokio::sync::watch::channel(false);
    let looping = tokio::spawn({
        let kernel = std::sync::Arc::clone(&kernel);
        async move { run_loop(&kernel, stopped).await }
    });

    // Capture runs: a line written now is captured.
    fs::write(project.join("sess-before.jsonl"), BEFORE)?;
    assert!(captured(&kernel, "stand_in/sess-before").await?, "capture runs before the outage");

    // Every query of a pass now fails: the loop's session points at a
    // database that does not exist, as a socket that dropped mid-pass
    // fails every request in flight on it.
    kernel.db().use_ns("superx").use_db("nowhere").await?;
    let failing = kernel.db().query("SELECT * FROM entity LIMIT 1").await.and_then(|r| r.check()).map(|_| ());
    assert!(failing.is_err(), "the outage is real: a query fails ({failing:?})");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!looping.is_finished(), "a failed pass does not end capture");

    // The substrate answers again; a line written now is captured.
    kernel.db().use_ns("superx").use_db("kernel").await?;
    common::sign_in(&kernel).await?;
    fs::write(project.join("sess-after.jsonl"), LINE)?;
    assert!(
        captured(&kernel, "stand_in/sess-after").await?,
        "capture went on: the line written after the outage was captured"
    );

    stop.send(true)?;
    looping.await??;
    Ok(())
}

/// Whether capture made the session `name` within twenty seconds, the
/// loop ticking every two.
async fn captured(kernel: &superx_kernel::Kernel, name: &str) -> Result<bool, Box<dyn Error>> {
    for _ in 0..40 {
        if kernel.find_entity_by_name("node_session", "attr_session_descriptor", name).await?.is_some() {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(false)
}
