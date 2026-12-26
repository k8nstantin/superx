//! `status`: whether the program runs, where its page is, and what it says
//! there of its reading. It asks no database.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::daemon::Live;
use crate::held::Held;
use crate::say::{percent, when};
use crate::system::System;
use crate::time::Zone;
use crate::{within, Error, Result, EXE_NAME};

/// What `status` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// For the operator.
    Words,
    /// One JSON object.
    Json,
}

/// The answer in JSON.
#[derive(Debug, Serialize)]
struct Said {
    running: bool,
    pid: Option<u32>,
    address: Option<String>,
    /// What the page System says.
    system: Option<System>,
    /// Why it says nothing.
    error: Option<String>,
}

/// What `status` prints of `live`, the running program, and whether it runs and
/// answers.
///
/// # Errors
///
/// The answer cannot be written as JSON, or a fault of the build.
pub async fn said(live: Option<Live>, form: Form) -> Result<(String, bool)> {
    let limit = Held::new()?.params().params.command;
    let system = match live {
        Some(live) => Some(ask(live.port, limit).await),
        None => None,
    };
    let is_well = matches!(system, Some(Ok(_)));
    let text = match form {
        Form::Words => words(live, system),
        Form::Json => json(live, system)?,
    };
    Ok((text, is_well))
}

fn json(live: Option<Live>, system: Option<Result<System>>) -> Result<String> {
    let (system, error) = match system {
        Some(Ok(system)) => (Some(system), None),
        Some(Err(e)) => (None, Some(e.said())),
        None => (None, None),
    };
    let said = Said {
        running: live.is_some(),
        pid: live.map(|live| live.pid),
        address: live.map(|live| live.address()),
        system,
        error,
    };
    let text = serde_json::to_string(&said);
    let text = text.map_err(|e| Error::Command(format!("the answer: {e}")))?;
    Ok(format!("{text}\n"))
}

fn words(live: Option<Live>, system: Option<Result<System>>) -> String {
    let Some(live) = live else {
        return format!("{EXE_NAME} does not run\n");
    };
    let mut lines = vec![format!("{EXE_NAME} runs: {live}")];
    match system {
        Some(Ok(system)) => lines.extend(reading(&system)),
        Some(Err(e)) => lines.push(format!("its page gives no answer: {}", e.said())),
        None => {}
    }
    lines.push(String::new());
    lines.join("\n")
}

fn reading(system: &System) -> Vec<String> {
    let at = |at| when(at, system.as_of, Zone::Here);
    let mut lines = Vec::new();
    if let Some(far) = system.first_read {
        lines.push(format!("the first read goes on: {}", percent(far)));
    }
    if let Some(last) = system.last_pass {
        lines.push(format!("last pass over the database: {}", at(last)));
    }
    if let Some(failing) = &system.failing {
        lines.push(format!(
            "its passes fail since {}: {}",
            at(failing.since),
            failing.why
        ));
    }
    if system.left > 0 {
        lines.push(format!("lines to be asked for again: {}", system.left));
    }
    let refused = system.refused.iter();
    lines.extend(refused.map(|name| format!("{name} is refused and runs on its fallback")));
    lines
}

/// What the page System says at `port` of this Mac.
async fn ask(port: u16, limit: Duration) -> Result<System> {
    let asking = async {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        // HTTP/1.0: the answer ends with the connection, and is not in chunks.
        let asked = format!("GET /api/system HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        stream.write_all(asked.as_bytes()).await?;
        let mut answer = String::new();
        // bounded-by: one answer of this program's own page System.
        stream.read_to_string(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    };
    let asking = async {
        let asked = asking.await;
        asked.map_err(|e| Error::Command(format!("no connection to its page: {e}")))
    };
    let answer = within(limit, "its page's answer", asking).await?;
    let body = answer.split_once("\r\n\r\n").map(|(_, body)| body);
    let system = body.and_then(|body| serde_json::from_str(body).ok());
    system.ok_or_else(|| Error::Command("its page's answer is not of its form".into()))
}
