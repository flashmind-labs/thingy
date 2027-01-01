//! `read_file`: reads a file on a device (see [`crate::tools::devices`]). Text
//! comes back as text and a picture as what it shows; any file but text is
//! kept with the chat, so the model can send it on with `send_file`.

use crate::account::user::User;
use crate::agent::images::{Crop, Describer, PICTURE_SIDE, View, run_image_work, view};
use crate::tools::{
    args::text,
    cards::image::image_mime,
    devices::{Devices, Need, Target},
    files::{Here, Loaded, attachment, load, read_on_mac},
};
use anyhow::Context;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use imagesize::ImageType;
use serde::Deserialize;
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
    /// Puts a picture in words for a model that cannot see it.
    describer: Option<Describer>,
    description: String,
}

impl ReadFileTool {
    pub(crate) fn new(
        user: Arc<User>,
        session_id: Uuid,
        devices: Arc<Devices>,
        describer: Option<Describer>,
    ) -> Self {
        let description = format!(
            "Read a file on a device. Text comes back as text (the first {MAX_TEXT_CHARS} \
             characters). A picture is shown to you, shrunk to at most {PICTURE_SIDE} pixels on \
             its longest side; to read small text or details, call again with `crop` to see that \
             part at full resolution. A picture or any other file, such as a PDF, is kept with \
             this chat and its file_id comes back, for send_file or document_index. {} To list or search folders, use \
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
            describer,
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
                "device": { "type": "string", "description": "The device it is on: a device's name, or mac. Default the server" },
                "crop": {
                    "type": "object",
                    "description": "Pictures only: the part to show, in pixels of the full picture, from its top left corner",
                    "properties": {
                        "x": { "type": "integer", "minimum": 0 },
                        "y": { "type": "integer", "minimum": 0 },
                        "width": { "type": "integer", "minimum": 1 },
                        "height": { "type": "integer", "minimum": 1 }
                    },
                    "required": ["x", "y", "width", "height"],
                    "additionalProperties": false
                }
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
        let crop = match ctx.args.get("crop").filter(|crop| !crop.is_null()) {
            Some(crop) => match Crop::deserialize(crop) {
                Ok(crop) => Some(crop),
                Err(error) => {
                    return Ok(ToolResult::failure(
                        id,
                        format!("`crop` is wrong: {error}."),
                    ));
                }
            },
            None => None,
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

        if is_picture(&loaded.data) {
            return self.show(&ctx, loaded, crop).await;
        }

        if crop.is_some() {
            return Ok(ToolResult::failure(
                id,
                "`crop` works only on a PNG, JPEG, WebP, GIF or HEIC picture.",
            ));
        }

        match readable(&loaded) {
            Some(text) => Ok(ToolResult::success(id, shown_text(text))),
            None => self.keep(id, loaded).await,
        }
    }
}

impl ReadFileTool {
    /// Shows the model a picture, or the `crop` of it. The whole picture is kept with the chat
    /// when it is first opened, not again for each crop.
    async fn show(
        &self,
        ctx: &ToolContext<'_>,
        loaded: Loaded,
        crop: Option<Crop>,
    ) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let name = loaded.name.clone();
        let (loaded, seen) = run_image_work(move || {
            let seen = view(&loaded.data, crop);
            (loaded, seen)
        })
        .await?;
        let View { part, size, full } = match (seen, crop) {
            (Ok(seen), _) => seen,
            (Err(error), Some(_)) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Could not show that part of the picture: {error:#}."),
                ));
            }
            (Err(error), None) => {
                let mut kept = self.keep(id, loaded).await?;
                kept.prepend_text(&format!("The picture could not be shown: {error:#}.\n"));
                return Ok(kept);
            }
        };

        let what = match crop {
            Some(_) => "Part of the picture",
            None => "The picture",
        };
        let said = format!(
            "{what} {name}, shown at {}x{} pixels. The full picture is {}x{}.",
            size.0, size.1, full.0, full.1
        );
        let sees = match (ctx.llm, &ctx.provider) {
            (Some(llm), Some(provider)) => provider.capabilities(&llm.model).await.images,
            _ => false,
        };
        let mut result = match (sees, &self.describer) {
            (true, _) => ToolResult::success(id, said).with_parts(vec![part]),
            (false, Some(describer)) => match describer.describe_file(&part, &name).await {
                Ok(words) => ToolResult::success(id, format!("{said} In words:\n{words}")),
                Err(error) => {
                    log::warn!("unable to describe a picture file: {error}");
                    ToolResult::success(id, format!("{said} It could not be put in words."))
                }
            },
            (false, None) => {
                ToolResult::success(id, format!("{said} No model here can see pictures."))
            }
        };

        if crop.is_none() {
            let kept = self.save(loaded).await?;
            result.prepend_text(&format!("{kept}\n"));
        }

        Ok(result)
    }

    /// Keeps a file that is not text with the chat, and says its id.
    async fn keep(&self, id: &str, loaded: Loaded) -> anyhow::Result<ToolResult> {
        if loaded.data.is_empty() {
            return Ok(ToolResult::failure(id, "The file is empty."));
        }

        Ok(ToolResult::success(id, self.save(loaded).await?))
    }

    /// Keeps `loaded` with the chat, and says its id.
    async fn save(&self, loaded: Loaded) -> anyhow::Result<String> {
        let size = loaded.data.len();
        let file = attachment(None, loaded)?;
        let file_id = self
            .user
            .save_file(self.session_id, &file.name, &file.mime, &file.data)
            .await
            .context("could not keep the file with the chat")?;

        Ok(format!(
            "{} is not text ({}, {size} bytes). It is kept as file {file_id}: send it to the \
             user with send_file, or save it on a device with send_file and `to`.",
            file.name, file.mime
        ))
    }
}

/// Whether `data` is a picture that can be shown, whatever the file's name says.
fn is_picture(data: &[u8]) -> bool {
    image_mime(data).is_some() || matches!(imagesize::image_type(data), Ok(ImageType::Heif(_)))
}

/// The file's text, when it is text: UTF-8 without NUL bytes.
pub(crate) fn readable(loaded: &Loaded) -> Option<&str> {
    let text = std::str::from_utf8(&loaded.data).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// What the model reads of a text file: all of it, or its start and a note.
pub(crate) fn shown_text(text: &str) -> String {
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
