//! The fields of a line of Antigravity, as far as anything here reads them.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::facts::Text;

#[derive(Deserialize)]
pub(crate) struct Raw {
    pub(crate) r#type: String,
    pub(crate) step_index: i64,
    pub(crate) status: Option<String>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) content: Option<String>,
    pub(crate) thinking: Option<Json>,
    pub(crate) model: Option<String>,
    pub(crate) input_tokens: Option<u64>,
    pub(crate) cache_read_tokens: Option<u64>,
    pub(crate) output_tokens: Option<u64>,
    #[serde(default)]
    pub(crate) tool_calls: Vec<ToolCall>,
}

#[derive(Deserialize)]
pub(crate) struct ToolCall {
    pub(crate) name: Text,
    pub(crate) args: Option<Json>,
}
