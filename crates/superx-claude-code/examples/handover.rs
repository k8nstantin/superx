//! `handover`: how far Claude Code's files are captured, handed from the
//! capture inside `superx` to this adapter and back, so that each goes on
//! exactly behind the other.
//!
//! - `handover take HOME`: old to new. It writes `carry.json`, which the
//!   adapter takes over at its next start. The database is only read.
//! - `handover give HOME`: new to old. It writes the positions of each project
//!   folder in the shape the old capture reads.
//! - `handover check HOME`: whether the files on the disk bear out what the
//!   adapter says it captured. It asks no database.
//!
//! LOOK FIRST that only one of the two runs: each would write every line. `take`
//! and `give` refuse while they can see the other: the old one by the newest
//! line of its log, the adapter by its lock. The old capture is switched off by
//! `superx modules disable capture`; that takes effect at its next pass.
//!
//! This file reads the command line; `handover/steps.rs` is what is done, and
//! `handover/old.rs` all that knows the old capture. It goes with the old kernel.

#[path = "handover/steps.rs"]
mod steps;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use steps::files::check;
use steps::{asked, give, in_time, take, Error, Result};
use superx_claude_code::instance::Instance;
use superx_kernel::Kernel;

#[derive(Parser)]
#[command(
    about = "Hands how far Claude Code's files are captured from the capture inside superx to superx-claude-code, and back"
)]
struct Cli {
    #[command(subcommand)]
    form: Form,
}

#[derive(Subcommand)]
enum Form {
    /// Old to new: writes the file the adapter takes over at its next start.
    Take {
        /// The instance's home.
        home: PathBuf,
    },
    /// New to old: writes the old capture's positions.
    Give {
        /// The instance's home.
        home: PathBuf,
    },
    /// Whether the files on the disk bear out what the adapter captured.
    Check {
        /// The instance's home.
        home: PathBuf,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let said = match Cli::parse().form {
        Form::Take { home } => taken(&home).await,
        Form::Give { home } => given(&home).await,
        Form::Check { home } => checked(&home).await,
    };
    let (text, code) = said.unwrap_or_else(|e| (format!("handover: {e}\n"), ExitCode::FAILURE));
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => code,
        Err(_) => ExitCode::FAILURE,
    }
}

async fn taken(home: &Path) -> Result<(String, ExitCode)> {
    let taken = take(&connected(home).await?, home).await?;
    Ok((taken.to_string(), ExitCode::SUCCESS))
}

async fn given(home: &Path) -> Result<(String, ExitCode)> {
    let given = give(&connected(home).await?, home).await?;
    Ok((given.to_string(), ExitCode::SUCCESS))
}

async fn checked(home: &Path) -> Result<(String, ExitCode)> {
    let checked = check(home).await?;
    let code = if checked.wrong.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    Ok((checked.to_string(), code))
}

async fn connected(home: &Path) -> Result<Kernel> {
    let at = Instance::read(home)?;
    let Some(password) = in_time("reading the credentials", at.password()).await? else {
        return Err(Error::Missing("the instance has no credentials"));
    };
    let (endpoint, namespace, database) = (&at.endpoint, &at.namespace, &at.database);
    let connecting =
        Kernel::connect_service_with_password(endpoint, namespace, database, &password);
    asked(connecting).await
}
