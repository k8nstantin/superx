//! `superx-ui status`: whether it runs, and where it serves.

use std::time::Duration;

use crate::fault::{within, Error, Result};
use crate::instance::Instance;
use crate::EXE_NAME;

/// Where the UI of `instance` serves, read from its port parameter: one
/// connection and one lookup by the module's name, made once for the
/// command, inside `limit` each.
///
/// # Errors
///
/// The substrate could not be reached or did not answer inside `limit`.
pub async fn url(instance: &Instance, limit: Duration) -> Result<String> {
    let kernel = instance.connect(limit).await?;
    within(limit, "reading the port", async { Ok::<_, Error>(crate::resolved_url(&kernel).await) }).await
}

/// What status says: whether it runs, by its pid, said first and whatever
/// the substrate does; then its address, or why the address is not known.
#[must_use]
pub fn said(pid: Option<u32>, url: &Result<String>) -> String {
    let runs = match pid {
        Some(pid) => format!("{EXE_NAME} is running (pid {pid})\n"),
        None => format!("{EXE_NAME} is not running (`{EXE_NAME} start` starts it)\n"),
    };
    match url {
        Ok(url) => format!("{runs}UI: {url}\n"),
        Err(e) => format!("{runs}UI: its address could not be read ({})\n", e.said()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_says_whether_it_runs_before_anything_else() {
        let at = Ok("http://127.0.0.1:5150".to_string());
        assert_eq!(said(Some(41), &at), "superx-ui is running (pid 41)\nUI: http://127.0.0.1:5150\n");
        assert_eq!(said(None, &at), "superx-ui is not running (`superx-ui start` starts it)\nUI: http://127.0.0.1:5150\n");
        let down = Err(Error::TimedOut { what: "reaching the substrate", limit_ms: 10_000 });
        assert_eq!(
            said(Some(41), &down),
            "superx-ui is running (pid 41)\nUI: its address could not be read (timed out: reaching the substrate took longer than 10000 ms)\n"
        );
    }
}
