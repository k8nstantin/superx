//! `superx-adapter-antigravity`: the Antigravity capture adapter's own
//! executable. It reads the command line and calls the library.
//!
//! - `superx-adapter-antigravity start | stop | status [--json] | run`
//!
//! `start` and `stop` run outside any runtime; `run` and `status` build one.
//! Its output is the command's answer to the operator, printed here and
//! nowhere else.

use std::path::{Path, PathBuf};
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
    let Cli { home, command } = Cli::parse();
    let result = match command.unwrap_or(Command::Status { json: false }) {
        Command::Start => start(&home),
        Command::Stop => daemon::stop(&home),
        Command::Run => run(&home).map(|()| String::new()),
        Command::Status { json } => return status(&home, json),
    };
    match result {
        Ok(text) => answer(&text),
        Err(e) => fail(&e),
    }
}

fn start(home: &Path) -> Result<String, Error> {
    let exe = std::env::current_exe().map_err(|e| Error::Command(format!("its own path: {e}")))?;
    daemon::start(&Instance::read(home)?, &exe)
}

/// `run`: refused while another runs, its lock held to the end, its log
/// opened, then the process itself.
fn run(home: &Path) -> Result<(), Error> {
    let instance = Instance::read(home)?;
    let _held = daemon::prepare(&instance)?;
    let rt = runtime()?;
    let ran = rt.block_on(serve::run(&instance)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
    serve::shut_down(rt, &daemon::PidFile::at(instance.pid_path()));
    ran
}

/// `status`: whether it runs is read before any runtime, instance or
/// database.
fn status(home: &Path, json: bool) -> ExitCode {
    let pid = daemon::live_pid(home);
    let instance = Instance::read(home);
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => return fail(&e),
    };
    // skill-allow: block_on — main is synchronous: no runtime runs here yet
    let said = rt.block_on(status::run(instance, pid, json, &mut std::io::stdout()));
    rt.shutdown_timeout(serve::shutdown_bound());
    match said {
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
    eprintln!("{EXE_NAME}: {}", e.said());
    ExitCode::FAILURE
}
