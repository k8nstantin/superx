//! `superx-adapter-antigravity`: the Antigravity capture adapter's own
//! executable. It reads the command line and calls the library.
//!
//! - `superx-adapter-antigravity start | stop | status [--json] | run`

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use superx_adapter_antigravity::instance::Instance;
use superx_adapter_antigravity::{daemon, status, Error, EXE_NAME};

#[derive(Parser)]
#[command(
    name = "superx-adapter-antigravity",
    version,
    about = "Captures every line of every Antigravity transcript, whole, into the SuperX kernel's tables"
)]
struct Cli {
    /// The SuperX instance's home, as `superx --home` takes it.
    #[arg(long, global = true, env = "SUPERX_HOME", default_value = ".")] // skill-allow: §9-default — the instance anchor itself
    home: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the adapter in the background.
    Start,
    /// Stop the running adapter.
    Stop,
    /// Whether it runs, its parameters, and how far each transcript is captured.
    Status {
        /// One JSON object and nothing else.
        #[arg(long)]
        json: bool,
    },
    /// Run the adapter in the foreground: what `start` runs.
    Run,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let instance = match Instance::read(&cli.home) {
        Ok(instance) => instance,
        Err(e) => return fail(&e),
    };
    let result = match cli.command.unwrap_or(Command::Status { json: false }) {
        Command::Start => std::env::current_exe()
            .map_err(|e| Error::Command(format!("its own path: {e}")))
            .and_then(|exe| daemon::start(&instance, &exe)),
        Command::Stop => daemon::stop(&instance),
        Command::Run => daemon::run(&instance).await.map(|()| String::new()),
        Command::Status { json } => {
            return match status::run(&instance, json, &mut std::io::stdout()).await {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => fail(&Error::Command(format!("status could not be written: {e}"))),
            }
        }
    };
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn fail(e: &Error) -> ExitCode {
    eprintln!("{EXE_NAME}: {e}");
    ExitCode::FAILURE
}
