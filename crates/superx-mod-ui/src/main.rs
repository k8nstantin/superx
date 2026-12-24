//! `superx-ui`: the UI module's own executable. It reads the command line
//! and calls the library.
//!
//! - `superx-ui start | stop | status | run`
//! - `superx-ui url`
//! - `superx-ui mainline [<repo> <ref> | <repo> --unset]`
//!
//! `start` and `stop` run outside any runtime; the others build one. Its
//! output is the command's answer to the operator, printed here and nowhere
//! else.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use superx_mod_ui::fault::{within, Error};
use superx_mod_ui::instance::Instance;
use superx_mod_ui::process::Bounds;
use superx_mod_ui::{daemon, process, status, EXE_NAME};

#[derive(Parser)]
#[command(name = "superx-ui", version, about = "The SuperX UI: the dashboard of one instance, served on the loopback address")]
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
    /// Start the UI in the background.
    Start,
    /// Stop the running UI.
    Stop,
    /// Whether it runs, and where it serves.
    Status,
    /// Run the UI in the foreground: what `start` runs.
    Run,
    /// Where the UI serves.
    Url,
    /// The branch each repository's work lands on: list, set or unset.
    Mainline {
        /// Nothing, `<repo> <ref>`, or `<repo> --unset`.
        #[arg(allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

fn main() -> ExitCode {
    let Cli { home, command } = Cli::parse();
    let result = match command.unwrap_or(Command::Status) {
        Command::Start => start(&home),
        Command::Stop => daemon::stop(&home),
        Command::Run => run(&home).map(|()| String::new()),
        Command::Status => return status(&home),
        Command::Url => own_command(&home, vec!["url".to_string()]),
        Command::Mainline { mut args } => {
            args.insert(0, "mainline".to_string());
            own_command(&home, args)
        }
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
    let ran = rt.block_on(process::run(&instance)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
    process::shut_down(rt, &daemon::PidFile::at(instance.pid_path()));
    ran
}

/// `status`: whether it runs is read before any runtime, instance or
/// database.
fn status(home: &Path) -> ExitCode {
    let pid = daemon::live_pid(home);
    let url = in_a_runtime(home, |instance, limit| async move { status::url(&instance, limit).await });
    print_answer(&status::said(pid, &url));
    if pid.is_some() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// `url` and `mainline`: the UI's own commands, each one connection and its
/// calls inside the call's bound.
fn own_command(home: &Path, args: Vec<String>) -> Result<String, Error> {
    in_a_runtime(home, |instance, limit| async move {
        let kernel = instance.connect(limit).await?;
        within(limit, "the command", superx_mod_ui::cli(&kernel, &args)).await
    })
}

/// `step` on the instance at `home`, in a runtime of its own that is shut
/// down inside its bound whatever a call is doing.
fn in_a_runtime<T, F, Fut>(home: &Path, step: F) -> Result<T, Error>
where
    F: FnOnce(Instance, std::time::Duration) -> Fut,
    Fut: std::future::Future<Output = Result<T, Error>>,
{
    let instance = Instance::read(home)?;
    let rt = runtime()?;
    let out = rt.block_on(step(instance, Bounds::of_the_process().call)); // skill-allow: block_on — main is synchronous: no runtime runs here yet
    rt.shutdown_timeout(process::shutdown_bound());
    out
}

fn runtime() -> Result<tokio::runtime::Runtime, Error> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Command(format!("no runtime: {e}")))
}

fn answer(text: &str) -> ExitCode {
    print_answer(text);
    ExitCode::SUCCESS
}

fn print_answer(text: &str) {
    print!("{text}");
}

fn fail(e: &Error) -> ExitCode {
    eprintln!("{EXE_NAME}: {}", e.said());
    ExitCode::FAILURE
}
