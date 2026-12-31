//! Wire schemas and identifier encodings for the Honcho v3.10 REST API.

use std::collections::BTreeMap;

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use iroh::EndpointId;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{memory::provider::MemoryBackendError, store::Scope};

/// Peer id representing the user (`Scope::User`) inside their Honcho workspace.
pub const USER_PEER_ID: &str = "user";
/// Peer id representing the assistant inside the user's Honcho workspace.
pub const ASSISTANT_PEER_ID: &str = "assistant";
/// Maximum UTF-8 characters per `MessageCreate.content` in Honcho v3 (`maxLength: 25000`).
pub const HONCHO_MAX_MESSAGE_CHARS: usize = 25_000;
/// Maximum items per `MessageBatchCreate` or `ConclusionBatchCreate` (`maxItems: 100`).
pub const HONCHO_MAX_BATCH_ITEMS: usize = 100;
/// Maximum UTF-8 bytes in a project or account scope name so base64url + prefix stays <= 512 chars.
const MAX_ENCODED_SCOPE_BYTES: usize = 360;

/// Validated configuration for one user's `HonchoMemoryProvider`.
#[derive(Clone)]
pub struct HonchoConfig {
    pub base_url: String,
    pub workspace_id: String,
    pub api_key: SecretString,
    pub save_messages: bool,
    pub timeout_ms: u32,
    pub max_cosine_distance: f64,
    /// When true, blocks private/loopback IP literals and pins DNS resolution to [`crate::account::credentials::net::PublicOnly`].
    pub public_only: bool,
}

/// Computes a deterministic, opaque Honcho workspace id (`<prefix>-<32 hex sha256>`) for `user_id`.
/// Isolates accounts even if two users share a prefix or Honcho organization key.
pub fn workspace_id_for(prefix: &str, user_id: &str) -> String {
    let digest = hex::encode(Sha256::digest(user_id.as_bytes()));
    format!("{prefix}-{}", &digest[..32])
}

/// Maps a Thingy [`Scope`] bijectively to a Honcho `observed_id` peer matching `^[a-zA-Z0-9_-]{1,512}$`.
pub fn peer_id_for_scope(scope: &Scope) -> Result<String> {
    match scope {
        Scope::User => Ok(USER_PEER_ID.to_owned()),
        Scope::Machine(endpoint) => Ok(format!("machine-{endpoint}")),
        Scope::Project(name) => {
            if name.len() > MAX_ENCODED_SCOPE_BYTES {
                return Err(MemoryBackendError::honcho(
                    "project scope name exceeds Honcho peer id limit",
                )
                .into());
            }
            Ok(format!(
                "project-{}",
                URL_SAFE_NO_PAD.encode(name.as_bytes())
            ))
        }
        Scope::Account(app) => {
            if app.len() > MAX_ENCODED_SCOPE_BYTES {
                return Err(MemoryBackendError::honcho(
                    "account scope name exceeds Honcho peer id limit",
                )
                .into());
            }
            Ok(format!(
                "account-{}",
                URL_SAFE_NO_PAD.encode(app.as_bytes())
            ))
        }
    }
}

/// Reverses [`peer_id_for_scope`]. Unknown or non-memory peers (such as `"assistant"`) return `None`
/// so they never leak into `Scope::User` or another scope.
pub fn scope_from_peer_id(peer_id: &str) -> Option<Scope> {
    if peer_id == USER_PEER_ID {
        return Some(Scope::User);
    }

    if peer_id == ASSISTANT_PEER_ID {
        return None;
    }

    if let Some(rest) = peer_id.strip_prefix("machine-") {
        return rest.parse::<EndpointId>().ok().map(Scope::Machine);
    }

    if let Some(rest) = peer_id.strip_prefix("project-") {
        let bytes = URL_SAFE_NO_PAD.decode(rest).ok()?;
        let name = String::from_utf8(bytes).ok()?;
        return Scope::project(&name).ok();
    }

    if let Some(rest) = peer_id.strip_prefix("account-") {
        let bytes = URL_SAFE_NO_PAD.decode(rest).ok()?;
        let app = String::from_utf8(bytes).ok()?;
        return Scope::account(&app).ok();
    }

    None
}

/// Formats a Thingy chat `Uuid` as a Honcho session id (`chat-<uuid>`).
pub fn session_id_for_chat(chat: Uuid) -> String {
    session_id_for_chat_epoch(chat, 0)
}

/// Formats a Thingy chat `Uuid` with an optional post-clear generation suffix (`chat-<uuid>-g<epoch>`)
/// so turns sent right after `ClearMemories` never collide with a soft-deleted Honcho session.
pub fn session_id_for_chat_epoch(chat: Uuid, epoch: u64) -> String {
    if epoch == 0 {
        format!("chat-{chat}")
    } else {
        format!("chat-{chat}-g{epoch}")
    }
}

/// Parses a Thingy chat `Uuid` back out of a Honcho session id (`chat-<uuid>` or `chat-<uuid>-g<epoch>`).
pub fn chat_from_session_id(session_id: &str) -> Option<Uuid> {
    let rest = session_id.strip_prefix("chat-")?;
    let uuid_part = rest.split_once("-g").map_or(rest, |(u, _)| u);
    uuid_part.parse::<Uuid>().ok()
}

/// Validates a conclusion or session identifier before interpolating it into a URL path segment.
pub fn validate_path_segment<'a>(id: &'a str, label: &str) -> Result<&'a str> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return Err(MemoryBackendError::honcho(format!("invalid Honcho {label}")).into());
    }

    if trimmed == "."
        || trimmed == ".."
        || trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '%'))
    {
        return Err(
            MemoryBackendError::honcho(format!("invalid characters in Honcho {label}")).into(),
        );
    }

    Ok(trimmed)
}

/// Splits `text` into non-empty chunks of at most `max_chars` Unicode scalar values,
/// preferring newline or space boundaries so long turn messages fit Honcho's 25,000-char limit.
pub fn chunk_message_content(text: &str, max_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_chars == 0 {
        return Vec::new();
    }

    if trimmed.chars().count() <= max_chars {
        return vec![trimmed.to_owned()];
    }

    let mut chunks = Vec::new();
    let mut rest = trimmed;

    while !rest.is_empty() {
        let mut limit_byte = rest.len();
        let mut last_newline = None;
        let mut last_space = None;

        for (count, (byte_idx, ch)) in rest.char_indices().enumerate() {
            if count == max_chars {
                limit_byte = byte_idx;
                break;
            }
            if ch == '\n' && count >= max_chars / 2 {
                last_newline = Some(byte_idx + ch.len_utf8());
            } else if ch.is_whitespace() && count >= (max_chars * 3) / 4 {
                last_space = Some(byte_idx + ch.len_utf8());
            }
        }

        let split_at = if limit_byte == rest.len() {
            rest.len()
        } else {
            last_newline.or(last_space).unwrap_or(limit_byte)
        };

        let piece = rest[..split_at].trim();
        if !piece.is_empty() {
            chunks.push(piece.to_owned());
        }

        rest = rest[split_at..].trim_start();
    }

    chunks
}

#[derive(Debug, Serialize)]
pub struct WorkspaceCreateRequest<'a> {
    pub id: &'a str,
}

#[derive(Debug, Deserialize)]
pub struct WorkspaceResponse {
    pub id: String,
}

#[derive(Debug, Serialize)]
pub struct PeerCreateRequest<'a> {
    pub id: &'a str,
}

#[derive(Debug, Deserialize)]
pub struct PeerResponse {
    pub id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct PeerContextResponse {
    #[serde(default)]
    pub representation: Option<String>,
    #[serde(default)]
    pub peer_card: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
pub struct PeerCardSetRequest<'a> {
    pub peer_card: &'a [&'a str],
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionPeerConfigInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observe_me: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observe_others: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct SessionCreateRequest<'a> {
    pub id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peers: Option<BTreeMap<String, SessionPeerConfigInput>>,
}

#[derive(Debug, Deserialize)]
pub struct SessionResponse {
    pub id: String,
}

#[derive(Debug, Default, Serialize)]
pub struct ListFilterRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageCreateItem {
    pub content: String,
    pub peer_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct MessageBatchCreateRequest {
    pub messages: Vec<MessageCreateItem>,
}

#[derive(Debug, Serialize)]
pub struct ConclusionCreateItem<'a> {
    pub content: &'a str,
    pub observer_id: &'a str,
    pub observed_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<&'a str>,
}

#[derive(Debug, Serialize)]
pub struct ConclusionBatchCreateRequest<'a> {
    pub conclusions: Vec<ConclusionCreateItem<'a>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConclusionResponse {
    pub id: String,
    pub content: String,
    pub observer_id: String,
    pub observed_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct ConclusionQueryRequest<'a> {
    pub query: &'a str,
    pub top_k: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct PageResponse<T> {
    pub items: Vec<T>,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub page: Option<u32>,
    #[serde(default)]
    pub size: Option<u32>,
    #[serde(default)]
    pub pages: Option<u32>,
}
