//! The adapter's entry in the OS's registry, kept in the order the kernel's
//! boot keeps a linked module's, as superx-recon keeps its own: registered
//! and starting, then active with its startup time or failed with why, and
//! disabled once it stops. It registers as an adapter (`NodeKind::Adapter`)
//! and is in no compile-time list: the kernel's boot walks its own inventory
//! only and leaves this entry alone.

use superx_kernel::types::RecordId;
use superx_kernel::{Kernel, KernelModuleDescriptor, NodeKind, Result};

use crate::ADAPTER_NAME;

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

/// Register (again, when it ran before) and say it is starting.
///
/// # Errors
///
/// [`superx_kernel::KernelError`] when the registry cannot be written.
pub async fn starting(kernel: &Kernel) -> Result<RecordId> {
    let entity = kernel.register_module(&descriptor()).await?;
    kernel.mark_starting(NodeKind::Adapter, ADAPTER_NAME).await?;
    Ok(entity)
}

/// Running, with its startup time.
///
/// # Errors
///
/// [`superx_kernel::KernelError`] when the registry cannot be written.
pub async fn active(kernel: &Kernel, startup_ms: u64) -> Result<()> {
    kernel.mark_active(NodeKind::Adapter, ADAPTER_NAME, startup_ms).await
}

/// It could not start, and why.
///
/// # Errors
///
/// [`superx_kernel::KernelError`] when the registry cannot be written.
pub async fn failed(kernel: &Kernel, why: &str) -> Result<()> {
    kernel.mark_failed(NodeKind::Adapter, ADAPTER_NAME, why, "startup").await
}

/// It stopped.
///
/// # Errors
///
/// [`superx_kernel::KernelError`] when the registry cannot be written.
pub async fn stopped(kernel: &Kernel) -> Result<()> {
    kernel.mark_disabled(NodeKind::Adapter, ADAPTER_NAME).await
}
