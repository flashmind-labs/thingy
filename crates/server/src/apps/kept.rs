//! Keeps the pictures and files app tools return with the chat, so the model can send one to
//! the user with `attach_file` instead of describing it. Nothing is posted unless it does.

use crate::{
    account::user::User,
    tools::attach_file::{self, Loaded, MAX_FILE},
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::{
    ContentPart,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

/// Wraps each tool so the files in its successful results are kept in chat `chat`.
pub(crate) fn wrap(tools: Vec<Arc<dyn Tool>>, files: &ChatFiles) -> Vec<Arc<dyn Tool>> {
    tools
        .into_iter()
        .map(|tool| {
            Arc::new(Kept {
                tool,
                files: files.clone(),
            }) as Arc<dyn Tool>
        })
        .collect()
}

/// Where a turn keeps the files its tools return: the user's chat.
#[derive(Clone)]
pub(crate) struct ChatFiles {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
}

impl ChatFiles {
    /// Keeps `loaded` with the chat and returns the line telling the model how to send it.
    pub(crate) async fn keep(&self, loaded: Loaded) -> Option<String> {
        let attachment = attach_file::attachment(None, loaded).ok()?;
        let saved = self
            .user
            .save_file(
                self.chat,
                &attachment.name,
                &attachment.mime,
                &attachment.data,
            )
            .await;
        let id = match saved {
            Ok(id) => id,
            Err(error) => {
                log::warn!("apps: unable to keep a tool's file: {error:#}");
                return None;
            }
        };

        let what = if attachment.picture {
            "Picture"
        } else {
            "File"
        };
        Some(format!(
            "{what} {} kept as file {id}; if the user wants it, send it with attach_file \
             file_id=\"{id}\".",
            attachment.name
        ))
    }
}

struct Kept {
    tool: Arc<dyn Tool>,
    files: ChatFiles,
}

#[async_trait]
impl Tool for Kept {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let mut result = self.tool.execute(ctx).await?;

        // A failed call keeps nothing.
        if !result.is_success() {
            return Ok(result);
        }

        let mut lines = Vec::new();

        for loaded in files(result.content()) {
            if let Some(line) = self.files.keep(loaded).await {
                lines.push(line);
            }
        }

        if !lines.is_empty() {
            lines.push(String::new());
            result.prepend_text(&lines.join("\n"));
        }

        Ok(result)
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.tool.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }
}

/// The files among `parts`, decoded, each at most `MAX_FILE` bytes.
fn files(parts: &[ContentPart]) -> Vec<Loaded> {
    parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::Image { media_type, data } => Some(("picture", media_type, data)),
            ContentPart::Document {
                media_type,
                filename,
                data,
            }
            | ContentPart::Video {
                media_type,
                filename,
                data,
            }
            | ContentPart::Audio {
                media_type,
                filename,
                data,
            } => Some((filename.as_str(), media_type, data)),
            _ => None,
        })
        .filter(|(_, _, data)| data.len() as u64 / 4 * 3 <= MAX_FILE)
        .filter_map(|(name, mime, data)| {
            Some(Loaded {
                name: name.to_owned(),
                mime: Some(mime.clone()),
                data: STANDARD.decode(data).ok()?,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/apps_kept.rs"]
mod tests;
