//! `superx-dashboard`: the dashboard's own executable. It reads the command
//! line and calls the library.
//!
//! - `superx-dashboard start | stop | status [--json] | run |
//!   param get NAME | param set NAME VALUE`
//!
//! `start` and `stop` run outside any runtime; the others build one.
//! Its output is the command's answer to the operator, printed here and
//! nowhere else.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use superx_dashboard::instance::Instance;
use superx_dashboard::settings::{self, Ask};
use superx_dashboard::status::Form;
use superx_dashboard::{daemon, serve, status, Error, EXE_NAME};

#[derive(Parser)]
#[command(
    name = "superx-dashboard",
    version,
    about = "Shows what the agents do, what they use, what came of it, and whether everything is captured"
)]
struct Cli {
    /// The SuperX instance's home.
    // skill-allow: §9-default — the instance anchor itself
    #[arg(long, global = true, env = "SUPERX_HOME", default_value = ".")]
    home: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the dashboard in the background and say where its page is.
    Start,
    /// Stop the running dashboard.
    Stop,
    /// Whether it runs, where its page is, and how far it has read.
    Status {
        /// One JSON object and nothing else.
        #[arg(long)]
        json: bool,
    },
    /// Run the dashboard in the foreground: what `start` runs.
    Run,
    /// Show or set one of its parameters.
    Param {
        #[command(subcommand)]
        ask: Ask,
    },
}

fn main() -> ExitCode {
    let Cli { home, command } = Cli::parse();
    let result = match command.unwrap_or(Command::Status { json: false }) {
        Command::Start => start(&home),
        Command::Stop => daemon::stop(&home),
        Command::Param { ask } => param(&home, &ask),
        Command::Run => run(&home).map(|()| String::new()),
        Command::Status { json: true } => return status(&home, Form::Json),
        Command::Status { json: false } => return status(&home, Form::Words),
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
    let held = daemon::prepare(&instance)?;
    let rt = runtime()?;
    let ran = rt.block_on(serve::run(&instance)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
    serve::shut_down(rt, &daemon::PidFile::at(instance.pid_path()));
    held.say_lost_lines();
    ran
}

/// `status`: whether it runs is read before any runtime. It asks no database.
/// It fails when the program does not run, or does not answer.
fn status(home: &Path, form: Form) -> ExitCode {
    let live = daemon::live(home);
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => return fail(&e),
    };
    // skill-allow: block_on — main is synchronous: no runtime runs here yet
    let said = rt.block_on(status::said(live, form));
    rt.shutdown_timeout(serve::shutdown_bound());
    match said {
        Ok((text, is_well)) => {
            let printed = answer(&text);
            if is_well {
                printed
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => fail(&e),
    }
}

/// `param`: one question to the database, or one value set.
fn param(home: &Path, ask: &Ask) -> Result<String, Error> {
    let instance = Instance::read(home)?;
    let rt = runtime()?;
    // skill-allow: block_on — main is synchronous: no runtime runs here yet
    let said = rt.block_on(settings::run(&instance, ask));
    rt.shutdown_timeout(serve::shutdown_bound());
    said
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
