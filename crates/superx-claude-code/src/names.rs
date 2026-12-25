//! What the adapter is called in the database, and its start: the names it
//! registers under, its agent, its two cursor types and the types of its
//! parameters. The adapter, the agent, the sessions and two of the parameters
//! are those the capture inside `superx` made, so they are found and gone on
//! with.

use superx_jeffe::value::RecordId;
use superx_jeffe::{
    AgentNames, Category, CursorCategory, CursorTypeSpec, Directory, Kernel, Lifecycle, MemoryTier,
    ModuleDescriptor, ModuleKind, TypeSpec,
};

use crate::tree::Owner;
use crate::{params, Result, ADAPTER_NAME};

/// The adapter as it registers.
pub const DESCRIPTOR: ModuleDescriptor = ModuleDescriptor {
    name: ADAPTER_NAME,
    version: env!("CARGO_PKG_VERSION"),
    kind: ModuleKind::Adapter,
    depends_on: &[],
};

/// The agent it captures: a session is named `claude_code/<its id>`.
pub const AGENT: AgentNames = AgentNames {
    agent: "claude_code",
    adapter: ADAPTER_NAME,
};

/// The cursor type of how far an owner's transcripts are captured.
pub const OFFSET_TYPE: CursorTypeSpec = CursorTypeSpec {
    uid: "claude_code_transcript_offset",
    category: CursorCategory::Telemetry,
    description: "Claude Code transcript read position (byte offset of each file of a session)",
};

/// The cursor type of which versions of an owner's side files are captured.
pub const VERSION_TYPE: CursorTypeSpec = CursorTypeSpec {
    uid: "claude_code_file_version",
    category: CursorCategory::Telemetry,
    description: "Claude Code files beside the transcripts (size and modification time of each, when captured)",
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

/// The name `owner` has in the database: the session's, or the agent's.
#[must_use]
pub fn owner_name(owner: &Owner) -> String {
    match owner {
        Owner::Session(session) => format!("{}/{session}", AGENT.agent),
        Owner::Agent => AGENT.agent.to_string(),
    }
}

/// What the adapter holds of the database's names for as long as it lives.
#[derive(Debug)]
pub struct Names {
    /// Its sessions, by name.
    pub directory: Directory,
    /// The adapter's own entity.
    pub entity: RecordId,
    /// What its rows are written with.
    pub ids: Ids,
}

/// The entities its rows are written with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ids {
    /// The agent's.
    pub agent: RecordId,
    /// The cursor type of the transcripts' positions.
    pub offset_type: RecordId,
    /// The cursor type of the side files' positions.
    pub version_type: RecordId,
}

impl Names {
    /// The calls of a start, once: the types its parameters have, every name
    /// there is, itself registered and starting, its agent and its two
    /// cursor types. `known` is given the adapter's entity as soon as it is there, so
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
        let offset_type = kernel.cursor_type(&OFFSET_TYPE).await?;
        let version_type = kernel.cursor_type(&VERSION_TYPE).await?;
        Ok(Self {
            directory,
            entity,
            ids: Ids {
                agent,
                offset_type,
                version_type,
            },
        })
    }
}
