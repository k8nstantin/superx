//! The fields of a line of Claude Code, as far as anything here reads them.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value as Json;
use superx_jeffe::value::Uuid;

use crate::facts::Text;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Raw {
    pub(crate) r#type: String,
    pub(crate) uuid: Option<Uuid>,
    pub(crate) timestamp: Option<DateTime<Utc>>,
    #[serde(default)]
    pub(crate) is_sidechain: bool,
    #[serde(default)]
    pub(crate) is_meta: bool,
    #[serde(default)]
    pub(crate) is_compact_summary: bool,
    pub(crate) agent_id: Option<Text>,
    pub(crate) cwd: Option<Text>,
    pub(crate) git_branch: Option<Text>,
    pub(crate) effort: Option<Text>,
    pub(crate) subtype: Option<String>,
    pub(crate) prompt_source: Option<String>,
    pub(crate) origin: Option<Origin>,
    pub(crate) message: Option<Message>,
    pub(crate) attachment: Option<Attachment>,
    pub(crate) content: Option<Json>,
    pub(crate) tool_use_result: Option<Json>,
    pub(crate) pr_repository: Option<Text>,
    pub(crate) pr_number: Option<u64>,
    pub(crate) tool_denial_kind: Option<Text>,
    pub(crate) interrupted_message_id: Option<Json>,
    pub(crate) user_feedback: Option<Json>,
    pub(crate) duration_ms: Option<f64>,
    pub(crate) compact_metadata: Option<Compacted>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Compacted {
    pub(crate) pre_tokens: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct Origin {
    pub(crate) kind: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Message {
    pub(crate) id: Option<Text>,
    pub(crate) model: Option<Text>,
    pub(crate) stop_reason: Option<String>,
    pub(crate) usage: Option<Usage>,
    pub(crate) content: Option<Content>,
}

#[derive(Default, Deserialize)]
pub(crate) struct Usage {
    pub(crate) input_tokens: Option<u64>,
    pub(crate) cache_read_input_tokens: Option<u64>,
    pub(crate) cache_creation_input_tokens: Option<u64>,
    pub(crate) cache_creation: Option<Creation>,
    pub(crate) output_tokens: Option<u64>,
    pub(crate) output_tokens_details: Option<Details>,
}

#[derive(Deserialize)]
pub(crate) struct Creation {
    pub(crate) ephemeral_5m_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct Details {
    pub(crate) thinking_tokens: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
pub(crate) struct Block {
    pub(crate) r#type: String,
    pub(crate) text: Option<String>,
    pub(crate) thinking: Option<String>,
    pub(crate) id: Option<Text>,
    pub(crate) name: Option<Text>,
    pub(crate) input: Option<Json>,
    pub(crate) tool_use_id: Option<Text>,
    pub(crate) content: Option<Json>,
    pub(crate) is_error: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Attachment {
    pub(crate) r#type: Option<String>,
    pub(crate) command_mode: Option<String>,
    pub(crate) origin: Option<Origin>,
    #[serde(default)]
    pub(crate) is_meta: bool,
    pub(crate) prompt: Option<Json>,
}
