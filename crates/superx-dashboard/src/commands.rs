//! Every command the program runs, behind one seam: git, gh and the adapters'
//! own `status`. None writes, none fetches, and none runs a program a
//! repository names.

use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use tokio::net::TcpStream;
use tokio::process::Command;

/// Settings under which git would run a program the repository names,
/// overridden on every call: `log.showSignature` hands a signed commit to the
/// repository's `gpg.program`, `core.fsmonitor` names a hook (git-config(1)).
const NO_PROGRAMS: [&str; 4] = [
    "-c",
    "log.showSignature=false",
    "-c",
    "core.fsmonitor=false",
];

/// Why a command said nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotSaid {
    /// There is no such program.
    #[error("the program is not there")]
    NotThere,
    /// It ended with an error, and how its error begins.
    #[error("{0}")]
    Refused(String),
    /// It did not end in time, and was ended.
    #[error("no answer in {0} s")]
    TimedOut(u64),
    /// Its answer is not of the form it should be.
    #[error("its answer is not of the form it should be")]
    Form,
}

/// What a command printed.
pub type Said = Result<String, NotSaid>;

/// Every call of a program, one method for each.
#[async_trait]
pub trait Commands: Send + Sync {
    /// `git -C folder args…`.
    async fn git(&self, folder: &Path, args: &[&str]) -> Said;
    /// `gh args…`.
    async fn gh(&self, args: &[&str]) -> Said;
    /// `program --home home status --json`: an adapter's own answer.
    async fn adapter(&self, program: &Path, home: &Path) -> Said;
    /// Whether something listens at this port of this Mac: a connection that
    /// is made and closed, and says nothing.
    async fn listens(&self, port: u16) -> bool;
}

/// The programs of this Mac.
#[derive(Debug, Clone, Copy)]
pub struct Machine;

#[async_trait]
impl Commands for Machine {
    async fn git(&self, folder: &Path, args: &[&str]) -> Said {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(folder)
            .args(NO_PROGRAMS)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0");
        run(command).await
    }

    async fn gh(&self, args: &[&str]) -> Said {
        let mut command = Command::new("gh");
        command
            .args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1");
        run(command).await
    }

    async fn adapter(&self, program: &Path, home: &Path) -> Said {
        let mut command = Command::new(program);
        command.arg("--home").arg(home).args(["status", "--json"]);
        run(command).await
    }

    async fn listens(&self, port: u16) -> bool {
        TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_ok()
    }
}

/// What `command` prints. Dropped, as at a limit or a stop, it is ended.
async fn run(mut command: Command) -> Said {
    command.stdin(Stdio::null()).kill_on_drop(true);
    let out = command.output().await.map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            NotSaid::NotThere
        } else {
            NotSaid::Refused(e.to_string())
        }
    })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let first = said.lines().next().unwrap_or("");
    Err(NotSaid::Refused(format!("{}: {first}", out.status)))
}

/// `asked`, given `limit`.
///
/// # Errors
///
/// [`NotSaid::TimedOut`] past the limit, else what `asked` gives.
pub async fn in_time<T>(
    limit: Duration,
    asked: impl std::future::Future<Output = Result<T, NotSaid>>,
) -> Result<T, NotSaid> {
    match tokio::time::timeout(limit, asked).await {
        Ok(said) => said,
        Err(_) => Err(NotSaid::TimedOut(limit.as_secs())),
    }
}

/// An answer in JSON, as what it should be.
///
/// # Errors
///
/// [`NotSaid::Form`] when it is not.
pub fn parsed<T: DeserializeOwned>(said: &str) -> Result<T, NotSaid> {
    serde_json::from_str(said).map_err(|_what_is_wrong| NotSaid::Form)
}
