//! Tests of the registry and the pid file (spec step 14, prove 21), against
//! a kernel on the in-memory engine.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use common::*;
use superx_adapter_antigravity::daemon::{self, PidFile};
use superx_adapter_antigravity::instance::Instance;
use superx_adapter_antigravity::ADAPTER_NAME;
use superx_kernel::NodeKind;

/// Prove 21, its first part: with the adapter registered, the kernel's boot
/// still returns Ok and the registry still finds it.
#[tokio::test]
async fn with_the_adapter_registered_boot_still_returns_ok() {
    let kernel = kernel().await;
    let root = Root::new();
    let capture = adapter(&kernel, &kernel, &root).await;
    superx_kernel::boot::boot(&kernel).await.expect("boot");
    let found = kernel
        // once: a test's own look at what was registered.
        .find_module_by_name(NodeKind::Adapter, ADAPTER_NAME)
        .await
        .expect("lookup");
    assert_eq!(found.as_ref(), Some(capture.entity()));
}

/// Prove 21, its second part: the pid file is written and removed; a pid
/// file naming a process that is not this executable is not a running
/// adapter.
#[tokio::test]
async fn the_pid_file_is_written_and_removed_and_another_process_is_not_the_adapter() {
    let home = Root::new();
    let instance = Instance::read(&home.0).expect("instance");
    let pid = PidFile::at(instance.pid_path());
    pid.write().await.expect("written");
    // bounded-by: one pid.
    let written = std::fs::read_to_string(instance.pid_path()).expect("read");
    assert_eq!(written, std::process::id().to_string());
    let check = instance.home.clone();
    let live = tokio::task::spawn_blocking(move || daemon::live_pid(&check))
        .await
        .expect("joined");
    assert_eq!(live, None, "this test's own process is not the adapter");
    pid.remove().await.expect("removed");
    assert!(!instance.pid_path().exists());
    pid.remove()
        .await
        .expect("one that is not there is removed: a stop can come before it is written");
}
