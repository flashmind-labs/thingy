//! Reads the current chat as saved, with every message the context may have dropped, or
//! another of the user's chats, such as the one a memory was learned in.

use super::memory::{arg, reply};
use crate::{
    account::user::User,
    memory::memories::{clip, keeper::parse_at},
    store::{StoredBody, StoredMessage},
};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

/// Characters of each message a read returns.
const MAX_READ_CHARS: usize = 3_000;
/// Characters around a match a search returns.
const SNIPPET_CHARS: usize = 300;
const MAX_MATCHES: usize = 20;
const DEFAULT_COUNT: usize = 20;
const MAX_COUNT: usize = 50;

/// The `chat` argument, which reads another of the user's chats.
const CHAT_ARG: &str = "Another chat of the user's to read, by the id a memory or cron_list gives. Defaults to this chat.";

/// Searches the current chat, or another of the user's, for a text.
pub(crate) struct ChatSearchTool {
    pub user: Arc<User>,
    pub chat: Uuid,
    /// Sees only messages sent before this time, in every chat.
    pub before: Option<DateTime<Utc>>,
}

/// Reads a range of the current chat's messages, or another of the user's.
pub(crate) struct ChatReadTool {
    pub user: Arc<User>,
    pub chat: Uuid,
    /// Sees only messages sent before this time, in every chat.
    pub before: Option<DateTime<Utc>>,
}

/// A saved message as the model reads it.
struct Line<'a> {
    from: String,
    text: &'a str,
}

fn line(message: &StoredMessage) -> Option<Line<'_>> {
    let (from, text) = match &message.body {
        StoredBody::User { content, .. } => ("user".to_owned(), content.as_str()),
        StoredBody::Scheduled { label, .. } => ("routine".to_owned(), label.as_str()),
        StoredBody::Assistant { content } | StoredBody::Thingy { content } => {
            ("assistant".to_owned(), content.as_str())
        }
        StoredBody::Tool { name, output, .. } => (format!("tool {name}"), output.as_str()),
        StoredBody::Member { name, content } => (format!("member {name}"), content.as_str()),
        StoredBody::Approval { .. } => return None,
    };
    Some(Line { from, text })
}

/// The messages of the chat the call names, else of `current`, oldest first; fails when that
/// chat is not the user's.
async fn messages(
    user: &User,
    current: Uuid,
    before: Option<DateTime<Utc>>,
    ctx: &ToolContext<'_>,
) -> Result<Result<Vec<StoredMessage>, ToolResult>> {
    let named = ctx.args.get("chat").and_then(Value::as_str).map(str::trim);
    let chat = match named.map(str::parse::<Uuid>) {
        None => current,
        Some(Ok(chat)) => chat,
        Some(Err(_)) => {
            return Ok(Err(ToolResult::failure(
                ctx.tool_call_id,
                "chat must be a chat id, as a memory gives it.",
            )));
        }
    };

    let messages = user
        .session_messages(chat)
        .await?
        .map(|messages| sent_before(messages, before))
        .filter(|messages| !messages.is_empty());

    Ok(match messages {
        Some(messages) => Ok(messages),
        None if chat == current => Err(ToolResult::failure(
            ctx.tool_call_id,
            "This chat has no saved messages to read.",
        )),
        None => Err(ToolResult::failure(
            ctx.tool_call_id,
            "The user has no chat with that id; it may have been deleted.",
        )),
    })
}

/// The `messages` sent before `before`, or all of them without it.
pub(crate) fn sent_before(
    mut messages: Vec<StoredMessage>,
    before: Option<DateTime<Utc>>,
) -> Vec<StoredMessage> {
    if let Some(before) = before {
        messages.retain(|message| message.sent_at < before);
    }

    messages
}

/// About `SNIPPET_CHARS` of `text` around the match at byte `at` of its lowercase `lower`.
fn snippet(text: &str, lower: &str, at: usize) -> String {
    let start = lower[..at]
        .chars()
        .count()
        .saturating_sub(SNIPPET_CHARS / 3);
    text.chars().skip(start).take(SNIPPET_CHARS).collect()
}

#[async_trait]
impl Tool for ChatSearchTool {
    fn name(&self) -> &str {
        "chat_search"
    }
    fn description(&self) -> &str {
        "Search every saved message of this chat, tool output included, for a text, ignoring case. Your context may have summarized older turns or dropped old tool output; use this to find what was said or returned there. Then read around a match with chat_read. With chat, search another of the user's chats instead."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "query":{"type":"string","description":"The text to look for."},
            "chat":{"type":"string","description":CHAT_ARG}
        },"required":["query"],"additionalProperties":false})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let query = arg(&ctx.args, "query")?.trim().to_lowercase();

        if query.is_empty() {
            return Ok(ToolResult::failure(ctx.tool_call_id, "The query is empty."));
        }

        let messages = match messages(&self.user, self.chat, self.before, &ctx).await? {
            Ok(messages) => messages,
            Err(failure) => return Ok(failure),
        };
        let matches: Vec<Value> = messages
            .iter()
            .enumerate()
            .filter_map(|(index, message)| {
                let line = line(message)?;
                let lower = line.text.to_lowercase();
                let at = lower.find(&query)?;
                Some(json!({
                    "index": index,
                    "time": message.sent_at.to_rfc3339(),
                    "from": line.from,
                    "snippet": snippet(line.text, &lower, at),
                }))
            })
            .take(MAX_MATCHES)
            .collect();
        reply(
            &ctx,
            json!({"messages": messages.len(), "matches": matches}),
        )
    }
}

#[async_trait]
impl Tool for ChatReadTool {
    fn name(&self) -> &str {
        "chat_read"
    }
    fn description(&self) -> &str {
        "Read this chat's saved messages in order, tool output included, starting at an index (0 is the first message). Your context may have summarized older turns or dropped old tool output; use this to see them as they were. Long messages are cut. To learn more about a memory, read the chat it gives with chat and at set to its at."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "start":{"type":"integer","minimum":0,"description":"Index of the first message to read. Defaults to 0."},
            "count":{"type":"integer","minimum":1,"maximum":MAX_COUNT,"description":"How many messages to read. Defaults to 20."},
            "chat":{"type":"string","description":CHAT_ARG},
            "at":{"type":"string","description":"Start at the first message from this local hour, like 2026-03-14 15, instead of start."}
        },"additionalProperties":false})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        let at = match ctx.args.get("at").and_then(Value::as_str) {
            Some(text) => match parse_at(text, self.user.zone().await) {
                Ok(at) => Some(at),
                Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
            },
            None => None,
        };
        let count = ctx
            .args
            .get("count")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_COUNT, |count| (count as usize).clamp(1, MAX_COUNT));
        let messages = match messages(&self.user, self.chat, self.before, &ctx).await? {
            Ok(messages) => messages,
            Err(failure) => return Ok(failure),
        };
        let start = match at {
            // From the hour on; a time after the last message reads the last ones.
            Some(at) => messages
                .iter()
                .position(|message| message.sent_at >= at)
                .unwrap_or_else(|| messages.len().saturating_sub(count)),
            None => ctx.args.get("start").and_then(Value::as_u64).unwrap_or(0) as usize,
        };
        let read: Vec<Value> = messages
            .iter()
            .enumerate()
            .skip(start)
            .take(count)
            .filter_map(|(index, message)| {
                let line = line(message)?;
                Some(json!({
                    "index": index,
                    "time": message.sent_at.to_rfc3339(),
                    "from": line.from,
                    "text": clip(line.text, MAX_READ_CHARS),
                }))
            })
            .collect();
        reply(&ctx, json!({"messages": messages.len(), "read": read}))
    }
}

#[cfg(test)]
#[path = "../tests/tools_chat.rs"]
mod tests;
