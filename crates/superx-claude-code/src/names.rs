//! What the adapter is called in the database, and its start: the names it
//! registers under, its agent, its cursor type and the types of its
//! parameters. They are those of `superx-claude-code`, so its
//! entities, its sessions and its positions are found and gone on from.

use superx_jeffe::value::RecordId;
use superx_jeffe::{
    AgentNames, Category, CursorCategory, CursorTypeSpec, Directory, Kernel, Lifecycle, MemoryTier,
    ModuleDescriptor, ModuleKind, TypeSpec,
};

use crate::{params, Result, ADAPTER_NAME};

/// The adapter as it registers.
pub const DESCRIPTOR: ModuleDescriptor = ModuleDescriptor {
    name: ADAPTER_NAME,
    version: env!("CARGO_PKG_VERSION"),
    kind: ModuleKind::Adapter,
    depends_on: &[],
};

/// The agent it captures: a session is named `claude_code/<conversation id>`.
pub const AGENT: AgentNames = AgentNames {
    agent: "claude_code",
    adapter: ADAPTER_NAME,
};

/// The cursor type of a transcript's position.
pub const CURSOR_TYPE: CursorTypeSpec = CursorTypeSpec {
    uid: "claude_code_transcript_offset",
    category: CursorCategory::Telemetry,
    description: "Claude Code transcript read position (byte offset of each file of a session)",
};

/// The types of the adapter's own parameters.
#[must_use]
pub fn own_types() -> [TypeSpec; params::NAMES.len()] {
    params::NAMES.map(|uid| TypeSpec {
        uid,
        category: Category::Attribute,
        memory_tier: MemoryTier::Working,
    })
}

/// The name of `conversation`'s session.
#[must_use]
pub fn session_name(conversation: &str) -> String {
    format!("{}/{conversation}", AGENT.agent)
}

/// What the adapter holds of the database's names for as long as it lives.
#[derive(Debug)]
pub struct Names {
    /// Its sessions, by name.
    pub directory: Directory,
    /// The adapter's own entity.
    pub entity: RecordId,
    /// The agent's.
    pub agent: RecordId,
    /// The cursor type of its positions.
    pub cursor_type: RecordId,
}

impl Names {
    /// The calls of a start, once: the types its parameters have, every name
    /// there is, itself registered and starting, its agent and its cursor
    /// type. `known` is given the adapter's entity as soon as it is there, so
    /// that a start which fails after it can be marked failed.
    ///
    /// # Errors
    ///
    /// A call of the kernel failed.
    pub async fn begin(kernel: &Kernel, known: &mut Option<RecordId>) -> Result<Self> {
        kernel.seed_types(&own_types()).await?;
        let mut directory = Directory::load(kernel, DESCRIPTOR, AGENT).await?;
        let entity = directory.register(kernel).await?;
        *known = Some(entity.clone());
        kernel
            .mark(&entity, ADAPTER_NAME, &Lifecycle::Starting)
            .await?;
        let agent = directory.agent(kernel).await?;
        let cursor_type = kernel.cursor_type(&CURSOR_TYPE).await?;
        Ok(Self {
            directory,
            entity,
            agent,
            cursor_type,
        })
    }
}
