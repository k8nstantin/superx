//! `superx-adapter-antigravity`: the Antigravity capture adapter's own
//! executable. It reads the command line and calls the library.
//!
//! - `superx-adapter-antigravity start | stop | status [--json] | run`
//!
//! `start` and `stop` run outside any runtime; `run` and `status` build one.
//! Its output is the command's answer to the operator, printed here and
//! nowhere else.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use superx_adapter_antigravity::instance::Instance;
use superx_adapter_antigravity::{daemon, serve, status, Error, EXE_NAME};

#[derive(Parser)]
#[command(
    name = "superx-adapter-antigravity",
    version,
    about = "Captures every line of every Antigravity transcript, whole, into the SuperX kernel's tables"
)]
struct Cli {
    /// The SuperX instance's home, as `superx --home` takes it.
    // skill-allow: §9-default — the instance anchor itself
    #[arg(long, global = true, env = "SUPERX_HOME", default_value = ".")]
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

fn main() -> ExitCode {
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
        Command::Run => run(&instance).map(|()| String::new()),
        Command::Status { json } => return status(&instance, json),
    };
    match result {
        Ok(text) => answer(&text),
        Err(e) => fail(&e),
    }
}

/// `run`: refused while one runs, its log opened, then the process itself,
/// its runtime shut down under a bound.
fn run(instance: &Instance) -> Result<(), Error> {
    let _log = daemon::prepare(instance)?;
    let rt = runtime()?;
    let ran = rt.block_on(serve::run(instance)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
                                                 // Never left to drop: a drop waits without end for a file read that
                                                 // never answers, on a thread of the runtime's (spec step 10).
    rt.shutdown_timeout(serve::shutdown_bound());
    ran
}

/// `status`: whether it runs, read before any runtime or database.
fn status(instance: &Instance, json: bool) -> ExitCode {
    let pid = daemon::live_pid(instance);
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => return fail(&e),
    };
    // skill-allow: block_on — main is synchronous: no runtime runs here yet
    match rt.block_on(status::run(instance, pid, json, &mut std::io::stdout())) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => fail(&Error::Command(format!("status could not be written: {e}"))),
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, Error> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Command(format!("no runtime: {e}")))
}

#[allow(clippy::print_stdout)] // skill-allow: allow — a command's answer to the operator is its output
fn answer(text: &str) -> ExitCode {
    print!("{text}");
    ExitCode::SUCCESS
}

#[allow(clippy::print_stderr)] // skill-allow: allow — a command's failure to the operator is its error output
fn fail(e: &Error) -> ExitCode {
    eprintln!("{EXE_NAME}: {e}");
    ExitCode::FAILURE
}
