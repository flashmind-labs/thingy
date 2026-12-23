//! `read_file`: reads a file on a device (see [`super::devices`]). Text
//! comes back as text; any other file is kept with the chat, so the model
//! can send it on with `send_file`.

use super::{
    args::text,
    devices::{Devices, Need, Target},
    files::{Here, Loaded, attachment, load, read_on_mac},
};
use crate::account::user::User;
use anyhow::Context;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use uuid::Uuid;

pub(crate) const NAME: &str = "read_file";

/// The most of a text file the model reads, in characters.
const MAX_TEXT_CHARS: usize = 40_000;

pub(crate) struct ReadFileTool {
    user: Arc<User>,
    session_id: Uuid,
    devices: Arc<Devices>,
    description: String,
}

impl ReadFileTool {
    pub(crate) fn new(user: Arc<User>, session_id: Uuid, devices: Arc<Devices>) -> Self {
        let description = format!(
            "Read a file on a device. Text comes back as text (the first {MAX_TEXT_CHARS} \
             characters); any other file, such as a PDF or a picture, is kept with this chat and \
             its file_id comes back, for send_file or index_document. {} To list or search folders, use \
             run_command.",
            devices.describe(
                "read",
                "On the server a relative path is inside /data/workspace.",
                "On the Mac ~ is the home folder, up to 15 MiB.",
            )
        );

        Self {
            user,
            session_id,
            devices,
            description,
        }
    }
}

#[async_trait]
impl Tool for ReadFileTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "The file's path, such as ~/Desktop/notes.txt" },
                "device": { "type": "string", "description": "The device it is on: a device's name, or mac. Default the server" }
            },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(300)
    }

    fn humanize(&self, args: &Value) -> String {
        let place = self.devices.place(text(args, "device"));

        match text(args, "path") {
            Some(path) => format!("Reading {path} {place}"),
            None => format!("Reading a file {place}"),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let Some(path) = text(&ctx.args, "path").map(Path::new) else {
            return Ok(ToolResult::failure(id, "Give `path`."));
        };

        let loaded = match self.devices.resolve(text(&ctx.args, "device"), Need::Read) {
            Ok(Target::Server) => {
                let path = match path.is_absolute() {
                    true => path.to_owned(),
                    false => self.devices.workspace.join(path),
                };
                load(Here::Path(&path))
                    .await
                    .map_err(|e| format!("Could not read the file: {e:#}"))
            }
            Ok(Target::Mac(desktop)) => read_on_mac(desktop, &ctx, path).await,
            Err(reason) => Err(reason),
        };
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        match readable(&loaded) {
            Some(text) => Ok(ToolResult::success(id, shown_text(text))),
            None => self.keep(id, loaded).await,
        }
    }
}

impl ReadFileTool {
    /// Keeps a file that is not text with the chat, and says its id.
    async fn keep(&self, id: &str, loaded: Loaded) -> anyhow::Result<ToolResult> {
        let size = loaded.data.len();
        let file = match attachment(None, loaded) {
            Ok(file) => file,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        let file_id = self
            .user
            .save_file(self.session_id, &file.name, &file.mime, &file.data)
            .await
            .context("could not keep the file with the chat")?;

        Ok(ToolResult::success(
            id,
            format!(
                "{} is not text ({}, {size} bytes). It is kept as file {file_id}: send it to the \
                 user with send_file, or save it on a device with send_file and `to`.",
                file.name, file.mime
            ),
        ))
    }
}

/// The file's text, when it is text: UTF-8 without NUL bytes.
pub(super) fn readable(loaded: &Loaded) -> Option<&str> {
    let text = std::str::from_utf8(&loaded.data).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// What the model reads of a text file: all of it, or its start and a note.
pub(super) fn shown_text(text: &str) -> String {
    let total = text.chars().count();

    if total <= MAX_TEXT_CHARS {
        return text.to_owned();
    }

    let start: String = text.chars().take(MAX_TEXT_CHARS).collect();
    format!(
        "{start}\n... (the first {MAX_TEXT_CHARS} of {total} characters; read the rest with \
         run_command, such as tail or sed -n)"
    )
}

#[cfg(test)]
#[path = "../tests/tools_read_file.rs"]
mod tests;
