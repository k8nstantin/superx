//! What the program is in the registry, and its registration.

use superx_jeffe::value::RecordId;
use superx_jeffe::{
    AgentNames, Category, Directory, Kernel, Lifecycle, MemoryTier, ModuleDescriptor, ModuleKind,
    TypeSpec,
};

use crate::{params, Error, Result, MODULE_NAME};

/// The program as it registers.
const DESCRIPTOR: ModuleDescriptor = ModuleDescriptor {
    name: MODULE_NAME,
    version: env!("CARGO_PKG_VERSION"),
    kind: ModuleKind::KernelModule,
    depends_on: &[],
};

/// It captures no agent: the directory wants a name, and nothing is made of
/// it.
const NO_AGENT: AgentNames = AgentNames {
    agent: MODULE_NAME,
    adapter: MODULE_NAME,
};

/// The program's entity, itself registered: the types of its parameters made,
/// every name in the state ledger read, once, and its descriptor written.
///
/// # Errors
///
/// A call of the kernel failed.
pub async fn entity(kernel: &Kernel) -> Result<RecordId> {
    let types: Vec<TypeSpec> = params::names()
        .map_err(Error::Fallbacks)?
        .into_iter()
        .map(|uid| TypeSpec {
            uid,
            category: Category::Attribute,
            memory_tier: MemoryTier::Working,
        })
        .collect();
    kernel.seed_types(&types).await?;
    let mut directory = Directory::load(kernel, DESCRIPTOR, NO_AGENT).await?;
    Ok(directory.register(kernel).await?)
}

/// Registered as [`entity`] does it, and marked starting: its entity. `known`
/// is given it as soon as it is there, so that a start which fails after it
/// can be marked failed.
///
/// # Errors
///
/// A call of the kernel failed.
pub async fn register(kernel: &Kernel, known: &mut Option<RecordId>) -> Result<RecordId> {
    let entity = entity(kernel).await?;
    *known = Some(entity.clone());
    kernel
        .mark(&entity, MODULE_NAME, &Lifecycle::Starting)
        .await?;
    Ok(entity)
}

/// Says in the log, once, that a parameter's value is refused.
pub fn log_refused(name: &str) {
    tracing::warn!(target: MODULE_NAME, parameter = name, "a parameter holds a value of the wrong shape: it runs on its fallback");
}
