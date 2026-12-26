//! `superx-claude-code`: the Claude Code capture adapter's own
//! executable. It reads the command line and calls the library.
//!
//! - `superx-claude-code start [--fresh] | stop | status [--all] [--json] |
//!   run [--fresh]`
//!
//! `start` and `stop` run outside any runtime; `run` and `status` build one.
//! Its output is the command's answer to the operator, printed here and
//! nowhere else.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use superx_claude_code::daemon::FirstStart;
use superx_claude_code::instance::Instance;
use superx_claude_code::status::Form;
use superx_claude_code::{daemon, serve, status, Error, EXE_NAME};

#[derive(Parser)]
#[command(
    name = "superx-claude-code",
    version,
    about = "Captures every line of every Claude Code transcript, and every file beside them, whole, into the SuperX kernel's tables"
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
    Start {
        /// Go on where neither this adapter nor another one's positions are.
        #[arg(long)]
        fresh: bool,
    },
    /// Stop the running adapter.
    Stop,
    /// Whether it runs, its parameters, how much is captured, and what waits.
    Status {
        /// Every transcript, and not only those with something not captured.
        #[arg(long)]
        all: bool,
        /// One JSON object and nothing else.
        #[arg(long)]
        json: bool,
    },
    /// Run the adapter in the foreground: what `start` runs.
    Run {
        /// As for start.
        #[arg(long)]
        fresh: bool,
    },
}

fn main() -> ExitCode {
    let Cli { home, command } = Cli::parse();
    let plain = Command::Status {
        all: false,
        json: false,
    };
    let result = match command.unwrap_or(plain) {
        Command::Start { fresh } => start(&home, first(fresh)),
        Command::Stop => daemon::stop(&home),
        Command::Run { fresh } => run(&home, first(fresh)).map(|()| String::new()),
        Command::Status { json: true, .. } => return status(&home, Form::Json),
        Command::Status { all: true, .. } => return status(&home, Form::Every),
        Command::Status { .. } => return status(&home, Form::Waiting),
    };
    match result {
        Ok(text) => answer(&text),
        Err(e) => fail(&e),
    }
}

fn first(fresh: bool) -> FirstStart {
    if fresh {
        FirstStart::Fresh
    } else {
        FirstStart::HandedOver
    }
}

fn start(home: &Path, first: FirstStart) -> Result<String, Error> {
    let exe = std::env::current_exe().map_err(|e| Error::Command(format!("its own path: {e}")))?;
    daemon::start(&Instance::read(home)?, &exe, first)
}

/// `run`: refused while another runs, its lock held to the end, its log
/// opened, then the process itself.
fn run(home: &Path, first: FirstStart) -> Result<(), Error> {
    let instance = Instance::read(home)?;
    let held = daemon::prepare(&instance, first)?;
    let rt = runtime()?;
    let ran = rt.block_on(serve::run(&instance)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
    serve::shut_down(rt, &daemon::PidFile::at(instance.pid_path()));
    held.say_lost_lines();
    ran
}

/// `status`: whether it runs is read before any runtime. It asks no database
/// and reads no parameter of the instance.
fn status(home: &Path, form: Form) -> ExitCode {
    let pid = daemon::live_pid(home);
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => return fail(&e),
    };
    // skill-allow: block_on — main is synchronous: no runtime runs here yet
    let said = rt.block_on(status::run(home, pid, form, &mut std::io::stdout()));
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
