//! superx-jeffe: the kernel, a library of database verbs.
//!
//! Every module and every adapter is a program of its own and uses this crate
//! to read and write the substrate. Nothing here runs by itself: no loop, no
//! task, no list of modules. Every call is under a time limit, and an error
//! says whether the call was not done or is not known to be done.
//!
//! What it does and why is in specs/kernel/624_superx_jeffe.xml; the rows it
//! writes are those of schema/kernel.surql, as the old kernel writes them.
//!
//! The order an adapter goes in: [`Kernel::connect`], [`Kernel::seed_types`],
//! [`Directory::load`], [`Directory::register`], [`Kernel::cursor_type`],
//! [`Kernel::positions`]; then, each pass, [`Kernel::values`] and, for each
//! transcript that grew, [`Kernel::batch`] and [`Kernel::write`].

mod batch;
mod connect;
mod directory;
mod error;
mod kernel;
mod limits;
mod line;
mod lines;
pub mod log;
mod registry;
mod rows;
mod stamp;
mod substrate;
mod types;
mod values;
mod waits;
mod weigh;

/// The values and ids of the substrate, so that no crate above this one names
/// the database's own.
pub use surrealdb::types as value;

pub use batch::{Batch, Line, Pushed, Reached, Written};
pub use connect::{Password, Place};
pub use directory::{AgentNames, Directory, SessionName};
pub use error::{Answer, Call, Failure, KernelError, Outcome, Result};
pub use kernel::{Kernel, Landed};
pub use limits::{Given, Limits};
pub use line::{parsed_copy, NoCopy, MOST_LEVELS};
pub use lines::{LineDatabase, LineHead, LineStore, LineText, Lines, NamedSession, Reader};
pub use registry::{Lifecycle, ModuleDescriptor, ModuleKind};
pub use rows::{NewEvent, NewMessage, Row, Rows, Table};
pub use stamp::{Clock, MachineClock};
pub use substrate::{Database, ModuleRecord, NameRow, Position, StateRow, Substrate, TypeRow};
pub use types::{Category, CursorCategory, CursorTypeSpec, MemoryTier, TypeSpec, KERNEL_TYPES};
