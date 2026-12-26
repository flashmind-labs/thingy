//! A chat's tool calls as the phone shows them, with their secrets blanked.

use super::{Phone, retryable};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tauri::State;
use thingy_proto::{GetToolArguments, GetToolLabels, HistoryTool, SPAWN_AGENT};
use thingy_report::{RedactError, arguments_detail, blanked_json, detail};
use tokio::join;
use uuid::Uuid;

/// Its result draws product cards, so it stays whole.
const SHOW_PRODUCTS: &str = "show_products";

/// The tools whose result names a file or pictures for the chat.
const SENDERS: [&str; 7] = [
    "send_file",
    "attach_file",
    "send_image",
    "image_gen",
    "video_gen",
    "audio_gen",
    "3d_gen",
];

/// The file or pictures a result holds, and nothing else it says.
#[derive(Serialize, Deserialize)]
struct Sent {
    #[serde(default)]
    file: Option<SentFile>,
    #[serde(default)]
    images: Vec<SentImage>,
}

#[derive(Serialize, Deserialize)]
struct SentFile {
    id: String,
    name: String,
    mime: String,
    size: u64,
}

/// A picture: an https address on the web, or a file kept with the chat.
#[derive(Serialize, Deserialize)]
struct SentImage {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    file: Option<SentFile>,
    #[serde(default)]
    caption: String,
}

/// What `tool` sent, as JSON for its card; None when it sent nothing.
fn sent(tool: &HistoryTool) -> Option<String> {
    if !tool.success || !SENDERS.contains(&tool.name.as_str()) {
        return None;
    }

    let sent: Sent = serde_json::from_str(&tool.output).ok()?;
    let empty = sent.file.is_none() && sent.images.is_empty();
    (!empty)
        .then(|| serde_json::to_string(&sent).ok())
        .flatten()
}

/// `tool` with the secrets in its output blanked, cut short as the desktop
/// cuts it. An agent's result stays whole JSON, for its card.
pub(super) fn shown(mut tool: HistoryTool) -> HistoryTool {
    if tool.name == SHOW_PRODUCTS {
        return tool;
    }

    if let Some(sent) = sent(&tool) {
        tool.output = sent;
        return tool;
    }

    let agent = (tool.name == SPAWN_AGENT)
        .then(|| serde_json::from_str(&tool.output).ok())
        .flatten();
    tool.output = checked(match agent {
        Some(value) => blanked_json(value).map(|value| value.to_string()),
        None => detail(&tool.output),
    });
    tool
}

/// Empty when the secrets could not be checked.
fn checked(text: Result<String, RedactError>) -> String {
    text.unwrap_or_else(|e| {
        log::warn!("a tool step's details were left out: {e}");
        String::new()
    })
}

/// What a chat's tool calls showed while they ran and were called with, by
/// call id.
#[derive(Serialize)]
pub(super) struct ToolDetails {
    labels: HashMap<String, String>,
    arguments: HashMap<String, String>,
}

/// What the server kept: nothing when it refuses, as one from before these
/// requests does. A lost connection stays an error, so the phone asks again.
fn kept<T: Default>(answer: anyhow::Result<T>) -> anyhow::Result<T> {
    match answer {
        Err(e) if !retryable(&e) => Ok(T::default()),
        answer => answer,
    }
}

/// The details of every tool call of chat `id`. Empty from a server that
/// does not keep them, and the steps then show without them.
#[tauri::command]
pub(super) async fn tool_details(phone: State<'_, Phone>, id: Uuid) -> tauri::Result<ToolDetails> {
    let labels = GetToolLabels { session_id: id };
    let arguments = GetToolArguments { session_id: id };
    let (labels, arguments) = join!(phone.read(&labels), phone.read(&arguments));

    Ok(ToolDetails {
        labels: kept(labels)?
            .into_iter()
            .map(|label| (label.call_id, label.description))
            .collect(),
        arguments: kept(arguments)?
            .into_iter()
            .map(|call| (call.call_id, checked(arguments_detail(&call.arguments))))
            .collect(),
    })
}

#[cfg(test)]
#[path = "tests/steps.rs"]
mod tests;
