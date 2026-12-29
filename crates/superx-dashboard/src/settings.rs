//! `param`: what one of the dashboard's parameters is, and setting it.
//! Written from the adapters' `settings.rs` on 2026-12-29.
//!
//! A value of the wrong shape is refused before it is written: nothing that
//! would run on a fallback is ever set from here.

use std::collections::HashMap;

use superx_jeffe::value::{SurrealValue as _, Value};
use superx_jeffe::{Kernel, Limits};

use crate::instance::Instance;
use crate::{params, start, Error, Result};

/// What is asked of a parameter, by its name.
#[derive(Debug, Clone, PartialEq, Eq, clap::Subcommand)]
pub enum Ask {
    /// Show what a parameter is, and whether it was set.
    Get {
        /// Its name, as `attr_dashboard_poll_secs`.
        name: String,
    },
    /// Set a parameter. VALUE is JSON: `60`, `'"text"'`, `'["a","b"]'`.
    Set {
        /// Its name, as `attr_dashboard_poll_secs`.
        name: String,
        /// The value, as JSON.
        value: String,
    },
}

/// Answers `ask` on the instance: connected, then [`answer`].
///
/// # Errors
///
/// As [`given`] and [`answer`], or the database cannot be reached.
pub async fn run(instance: &Instance, ask: &Ask) -> Result<String> {
    let given = given(ask)?;
    let limit = resolved(&HashMap::new())?.params.command;
    let place = instance.place(limit).await?;
    let kernel = Kernel::connect(place, Limits::default()).await?;
    answer(&kernel, ask, given).await
}

/// The value `ask` would set, none when it sets none. No call.
///
/// # Errors
///
/// No parameter has the name, the value is not JSON, or it is not of the
/// parameter's shape.
pub fn given(ask: &Ask) -> Result<Option<Value>> {
    let (Ask::Get { name } | Ask::Set { name, .. }) = ask;
    let names = params::names().map_err(Error::Fallbacks)?;
    if !names.contains(&name.as_str()) {
        return Err(Error::Command(format!(
            "no parameter is named {name}; there are {}",
            names.join(", ")
        )));
    }
    let Ask::Set { value, .. } = ask else {
        return Ok(None);
    };
    let json: serde_json::Value = serde_json::from_str(value)
        .map_err(|e| Error::Command(format!("the value for {name} is not JSON: {e}")))?;
    let value = json.into_value();
    let set = HashMap::from([(name.clone(), value.clone())]);
    if resolved(&set)?.refused.contains_key(name) {
        return Err(Error::Command(format!(
            "the value for {name} is not of its shape: nothing was set; its fallback is {}",
            params::fallback(name).map_err(Error::Fallbacks)?
        )));
    }
    Ok(Some(value))
}

/// Sets what is `given`, then says what the parameter is now.
///
/// The program's entity is found as a start finds it: every name read once,
/// and its descriptor written again. About ten calls, made once for a command.
///
/// # Errors
///
/// A call of the kernel failed.
pub async fn answer(kernel: &Kernel, ask: &Ask, given: Option<Value>) -> Result<String> {
    let (Ask::Get { name } | Ask::Set { name, .. }) = ask;
    let entity = start::entity(kernel).await?;
    if let Some(value) = given {
        kernel.set_value(&entity, name, value).await?;
    }
    let values = kernel.values(&entity, &[name]).await?;
    said(name, &values)
}

/// The parameter as it stands, in one line.
fn said(name: &str, values: &HashMap<String, Value>) -> Result<String> {
    let Some(set) = values.get(name) else {
        let fallback = params::fallback(name).map_err(Error::Fallbacks)?;
        return Ok(format!("{name} = {fallback} (not set: its fallback)\n"));
    };
    let shown = set.clone().into_json_value();
    let refused = resolved(values)?.refused.contains_key(name);
    let note = if refused {
        " (refused: it runs on its fallback)"
    } else {
        ""
    };
    Ok(format!("{name} = {shown}{note}\n"))
}

fn resolved(set: &HashMap<String, Value>) -> Result<params::Resolved> {
    params::resolve(set).map_err(Error::Fallbacks)
}
