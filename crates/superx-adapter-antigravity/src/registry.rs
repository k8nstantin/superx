//! The adapter's entry in the OS's registry, kept in the order the kernel's
//! boot keeps a linked module's, as superx-recon keeps its own: registered
//! and starting, then active with its startup time or failed with why, and
//! disabled once it stops. It registers as an adapter (`NodeKind::Adapter`)
//! and is in no compile-time list: the kernel's boot walks its own inventory
//! only and leaves this entry alone.

use std::time::Duration;

use superx_kernel::types::RecordId;
use superx_kernel::{KernelModuleDescriptor, NodeKind};

use crate::store::Store;
use crate::{within, Result, ADAPTER_NAME};

/// The adapter's descriptor.
#[must_use]
pub fn descriptor() -> KernelModuleDescriptor {
    KernelModuleDescriptor {
        name: ADAPTER_NAME,
        version: env!("CARGO_PKG_VERSION"),
        kind: NodeKind::Adapter,
        depends_on: &[],
        required_metamodel: &[],
    }
}

/// Register (again, when it ran before) and say it is starting: the
/// registry entity, which the process holds and never looks up again.
///
/// # Errors
///
/// The registry could not be written inside `limit`.
pub async fn starting(store: &dyn Store, limit: Duration) -> Result<RecordId> {
    let entity = within(limit, "registering", store.register()).await?;
    within(limit, "saying it is starting", store.mark_starting()).await?;
    Ok(entity)
}

/// Running, with its startup time.
///
/// # Errors
///
/// The registry could not be written inside `limit`.
pub async fn active(store: &dyn Store, startup_ms: u64, limit: Duration) -> Result<()> {
    within(limit, "saying it is active", store.mark_active(startup_ms)).await
}

/// It could not start, and why.
///
/// # Errors
///
/// The registry could not be written inside `limit`.
pub async fn failed(store: &dyn Store, why: &str, limit: Duration) -> Result<()> {
    within(limit, "saying it failed", store.mark_failed(why)).await
}

/// It stopped.
///
/// # Errors
///
/// The registry could not be written inside `limit`.
pub async fn stopped(store: &dyn Store, limit: Duration) -> Result<()> {
    within(limit, "saying it stopped", store.mark_disabled()).await
}
