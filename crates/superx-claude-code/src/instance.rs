//! The SuperX instance this executable belongs to, read as `superx` reads it:
//! the connection from
//! `<home>/params/superx.json`, the service password from
//! `SUPERX_KERNEL_PASSWORD` or the credentials file beside the datastore. It
//! reads them and never writes there. What is its own (its pid file, its lock,
//! its logs and what it writes down for status) lives under `<home>/modules/adapter_claude_code/`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use superx_jeffe::{Kernel, Limits, Password, Place};

use crate::{within, Error, Result, ADAPTER_NAME, EXE_NAME, LOCK_FILE};

/// Where `superx` falls back to when its params file names nothing: the
/// same values, read the same way.
const FALLBACK_ENDPOINT: &str = "ws://127.0.0.1:8000"; // skill-allow: §9-default — superx's own fallback, persisted by `superx --initialize`
const FALLBACK_NAMESPACE: &str = "superx"; // skill-allow: §9-default — superx's own fallback, persisted by `superx --initialize`
const FALLBACK_DATABASE: &str = "kernel"; // skill-allow: §9-default — superx's own fallback, persisted by `superx --initialize`
const FALLBACK_DATA_DIR: &str = "db/superx-v2.db"; // skill-allow: §9-default — superx's own fallback, persisted by `superx --initialize`
const FALLBACK_LOG_FILTER: &str = "info"; // skill-allow: §9-default — superx's own fallback, persisted by `superx --initialize`

/// The service password's environment variable, as `superx` reads it.
pub const PASSWORD_ENV: &str = "SUPERX_KERNEL_PASSWORD";

/// The fields of `params/superx.json` this executable reads.
#[derive(Debug, Default, Deserialize)]
struct Params {
    endpoint: Option<String>,
    namespace: Option<String>,
    database: Option<String>,
    data_dir: Option<String>,
    log_filter: Option<String>,
}

/// The adapter's own folder in the instance at `home`.
fn module_dir(home: &Path) -> PathBuf {
    home.join("modules").join(ADAPTER_NAME)
}

/// The adapter's pid file in the instance at `home`: known from the home
/// alone, so whether it runs is said when the instance cannot be read.
#[must_use]
pub fn pid_path(home: &Path) -> PathBuf {
    module_dir(home).join(format!("{EXE_NAME}.pid"))
}

/// The file a running adapter holds locked in the instance at `home`. It
/// stays when the adapter ends: the lock is what counts, not the file.
#[must_use]
pub fn lock_path(home: &Path) -> PathBuf {
    module_dir(home).join(LOCK_FILE)
}

/// What a running adapter writes down for `status`, in the instance at `home`.
#[must_use]
pub fn state_path(home: &Path) -> PathBuf {
    module_dir(home).join("state.json")
}

/// The positions the capture before this adapter handed over, in the instance
/// at `home`.
#[must_use]
pub fn carry_path(home: &Path) -> PathBuf {
    module_dir(home).join("carry.json")
}

/// One instance, as this executable finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The instance's home.
    pub home: PathBuf,
    /// The substrate's endpoint.
    pub endpoint: String,
    /// The substrate's namespace.
    pub namespace: String,
    /// The substrate's database.
    pub database: String,
    /// The datastore's folder; the credentials file is beside it.
    pub data_dir: PathBuf,
    /// What it logs, as `superx` logs: the instance's `log_filter`.
    pub log_filter: String,
}

impl Instance {
    /// Read the instance at `home`. A missing params file is the fallbacks,
    /// as it is for `superx`; an unreadable one is an error.
    ///
    /// # Errors
    ///
    /// The params file's path and what was wrong with it.
    pub fn read(home: &Path) -> Result<Self> {
        let path = home.join("params").join("superx.json");
        // bounded-by: the instance's params file, a few hundred bytes `superx` writes.
        let params = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Params>(&text)
                .map_err(|source| Error::NotJson { path, source })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Params::default(),
            Err(source) => return Err(Error::Io { path, source }),
        };
        let data_dir = params.data_dir.as_deref().unwrap_or(FALLBACK_DATA_DIR);
        let data_dir = if Path::new(data_dir).is_absolute() {
            PathBuf::from(data_dir)
        } else {
            home.join(data_dir)
        };
        Ok(Self {
            home: home.to_path_buf(),
            endpoint: params
                .endpoint
                .unwrap_or_else(|| FALLBACK_ENDPOINT.to_string()),
            namespace: params
                .namespace
                .unwrap_or_else(|| FALLBACK_NAMESPACE.to_string()),
            database: params
                .database
                .unwrap_or_else(|| FALLBACK_DATABASE.to_string()),
            data_dir,
            log_filter: params
                .log_filter
                .unwrap_or_else(|| FALLBACK_LOG_FILTER.to_string()),
        })
    }

    /// The service password: the environment first, then the credentials
    /// file `superx --initialize` wrote beside the datastore. A file that
    /// cannot be read is no password, as it is for `superx`.
    pub async fn password(&self) -> Option<String> {
        if let Ok(pw) = std::env::var(PASSWORD_ENV) {
            if !pw.is_empty() {
                return Some(pw);
            }
        }
        let path = self
            .data_dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("superx-credentials");
        // bounded-by: the credentials file, one password `superx` wrote.
        let text = tokio::fs::read_to_string(path).await.ok()?;
        Some(text.trim_end_matches(['\r', '\n']).to_string()).filter(|s| !s.is_empty())
    }

    /// Connect to the instance's database as its service account, reading the
    /// password within `limit`. The kernel's own limits hold for its calls.
    ///
    /// # Errors
    ///
    /// No credentials, or a database that refused or did not answer.
    pub async fn connect(&self, limit: Duration) -> Result<Kernel> {
        let reading = async { Ok::<_, Error>(self.password().await) };
        let Some(password) = within(limit, "reading the service password", reading).await? else {
            return Err(Error::Command(format!(
                "no credentials: export {PASSWORD_ENV} or run `superx --initialize` first"
            )));
        };
        let place = Place {
            endpoint: self.endpoint.clone(),
            namespace: self.namespace.clone(),
            database: self.database.clone(),
            password: Password::new(password),
        };
        Ok(Kernel::connect(place, Limits::default()).await?)
    }

    /// This adapter's own folder in the instance.
    #[must_use]
    pub fn module_dir(&self) -> PathBuf {
        module_dir(&self.home)
    }

    /// Its pid file, written while it runs.
    #[must_use]
    pub fn pid_path(&self) -> PathBuf {
        pid_path(&self.home)
    }

    /// Its log folder.
    #[must_use]
    pub fn log_dir(&self) -> PathBuf {
        self.module_dir().join("logs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch home, removed when dropped, a failed test included.
    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "superx-claude-code-instance-{}",
                superx_jeffe::value::Uuid::new_v7()
            ));
            std::fs::create_dir_all(dir.join("params")).expect("dir");
            Self(dir)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            assert!(
                removed.is_ok() || std::thread::panicking(),
                "scratch home {} not removed: {removed:?}",
                self.0.display()
            );
        }
    }

    #[test]
    fn an_instance_reads_its_params_and_falls_back_as_superx_does() {
        let scratch = Home::new();
        let home = &scratch.0;
        let none = Instance::read(home).expect("no params file is the fallbacks");
        assert_eq!(none.endpoint, "ws://127.0.0.1:8000");
        assert_eq!(none.data_dir, home.join("db/superx-v2.db"));
        std::fs::write(
            home.join("params/superx.json"),
            r#"{"endpoint":"ws://127.0.0.1:9000","namespace":"n","database":"d","data_dir":"/abs/x.db","log_filter":"debug"}"#,
        )
        .expect("write");
        let set = Instance::read(home).expect("read");
        assert_eq!(
            (
                set.endpoint.as_str(),
                set.namespace.as_str(),
                set.database.as_str()
            ),
            ("ws://127.0.0.1:9000", "n", "d")
        );
        assert_eq!(set.data_dir, PathBuf::from("/abs/x.db"));
        std::fs::write(home.join("params/superx.json"), "{not json").expect("write");
        let refused = Instance::read(home).expect_err("an unreadable params file is said");
        let said = refused.said();
        assert!(
            said.starts_with("file: ") && said.contains("params/superx.json"),
            "{said}"
        );
    }

    #[test]
    fn its_folder_holds_its_pid_file_and_its_logs() {
        let scratch = Home::new();
        let home = &scratch.0;
        let instance = Instance::read(home).expect("read");
        assert_eq!(
            instance.module_dir(),
            home.join("modules/adapter_claude_code")
        );
        assert_eq!(
            instance.pid_path(),
            home.join("modules/adapter_claude_code/superx-claude-code.pid")
        );
        assert_eq!(
            instance.log_dir(),
            home.join("modules/adapter_claude_code/logs")
        );
    }
}
