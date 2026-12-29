//! `param`: what one of the adapter's parameters is, and setting it. The
//! running adapter reads them itself at the start of each pass, so a value set
//! here needs no restart.
//! Written from `superx-antigravity`'s `settings.rs` on 2026-12-29.
//!
//! A value of the wrong shape is refused before it is written: nothing that
//! would run on a fallback, or stop capture, is ever set from here.

use std::collections::HashMap;

use superx_jeffe::value::{SurrealValue as _, Value};
use superx_jeffe::{Directory, Kernel};

use crate::instance::Instance;
use crate::names::{own_types, AGENT, DESCRIPTOR};
use crate::params::{self, NAMES, SWITCH};
use crate::{Error, Result};

/// What is asked of a parameter, by its name.
#[derive(Debug, Clone, PartialEq, Eq, clap::Subcommand)]
pub enum Ask {
    /// Show what a parameter is, and whether it was set.
    Get {
        /// Its name, as `attr_claude_code_poll_secs`.
        name: String,
    },
    /// Set a parameter. VALUE is JSON: `60`, `'"text"'`, `'["a","b"]'`.
    Set {
        /// Its name, as `attr_claude_code_poll_secs`.
        name: String,
        /// The value, as JSON.
        value: String,
    },
}

/// Answers `ask` on the instance: connected, then [`answer`].
///
/// # Errors
///
/// As [`answer`], or the database cannot be reached.
pub async fn run(instance: &Instance, ask: &Ask) -> Result<String> {
    let given = given(ask)?;
    let limit = params::fallback(None).params.call_limit();
    let kernel = instance.connect(limit).await?;
    answer(&kernel, ask, given).await
}

/// The value `ask` would set, none when it sets none. No call.
///
/// # Errors
///
/// No parameter has the name, the value is not JSON, or it is not of the
/// parameter's shape; each says what is wanted.
pub fn given(ask: &Ask) -> Result<Option<Value>> {
    let (Ask::Get { name } | Ask::Set { name, .. }) = ask;
    if name != SWITCH && !NAMES.contains(&name.as_str()) {
        return Err(Error::Command(format!(
            "no parameter is named {name}; there are {SWITCH}, {}",
            NAMES.join(", ")
        )));
    }
    let Ask::Set { value, .. } = ask else {
        return Ok(None);
    };
    let json: serde_json::Value = serde_json::from_str(value)
        .map_err(|e| Error::Command(format!("the value for {name} is not JSON: {e}")))?;
    let value = json.into_value();
    let set = HashMap::from([(name.clone(), value.clone())]);
    params::switched_on(set.get(SWITCH))?;
    if let Some(refused) = params::from_values(&set, None).refused().next() {
        return Err(Error::Command(format!(
            "{name} takes {}: nothing was set",
            refused.wanted
        )));
    }
    Ok(Some(value))
}

/// Sets what is `given`, then says what the parameter is now.
///
/// The adapter's entity is found as a start finds it: every name read once,
/// and its descriptor written again. About ten calls, made once for a command.
///
/// # Errors
///
/// A call of the kernel failed.
pub async fn answer(kernel: &Kernel, ask: &Ask, given: Option<Value>) -> Result<String> {
    let (Ask::Get { name } | Ask::Set { name, .. }) = ask;
    kernel.seed_types(&own_types()).await?;
    let mut directory = Directory::load(kernel, DESCRIPTOR, AGENT).await?;
    let entity = directory.register(kernel).await?;
    if let Some(value) = given {
        kernel.set_value(&entity, name, value).await?;
    }
    let values = kernel.values(&entity, &[name]).await?;
    Ok(said(name, &values))
}

/// The parameter as it stands, in one line.
fn said(name: &str, values: &HashMap<String, Value>) -> String {
    let Some(set) = values.get(name) else {
        let all = params::fallback(None).settings;
        let fallback = all.iter().find(|s| s.name == name);
        let value = fallback.map_or("\"enabled\"".to_string(), |s| s.value.to_string());
        return format!("{name} = {value} (not set: its fallback)\n");
    };
    let shown = set.clone().into_json_value();
    match params::from_values(values, None).refused().next() {
        Some(refused) => format!("{name} = {shown} (refused: it takes {})\n", refused.wanted),
        None => format!("{name} = {shown}\n"),
    }
}
