//! Sends the user a file from the server's own disk or the web, kept with
//! the chat. A picture comes back in the shape `image_gen` uses and any
//! other file in the shape `send_file` uses, so the apps draw them the same
//! way: a picture inline, anything else as a file card.

use super::{
    args::text,
    fetch,
    file::{clean_name, mime_for},
    image::image_mime,
};
use crate::account::user::User;
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

/// The tool's name, which the apps look for.
pub(crate) const NAME: &str = "attach_file";
/// The largest file it sends. The bytes are kept in one database row, so it
/// reads the whole file first.
pub(super) const MAX_FILE: u64 = 100 * 1024 * 1024;
/// The longest caption kept.
const MAX_CAPTION: usize = 200;

pub(crate) struct AttachFileTool {
    pub(crate) user: Arc<User>,
    pub(crate) session_id: Uuid,
}

/// Where the file comes from, by which argument was given.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Source<'a> {
    Path(&'a Path),
    Url(&'a str),
}

/// The bytes read from a source, with what it says of their name and type.
#[derive(Debug)]
pub(super) struct Loaded {
    pub(super) name: String,
    pub(super) mime: Option<String>,
    pub(super) data: Vec<u8>,
}

/// A checked file, ready to keep.
#[derive(Debug)]
pub(super) struct Attachment {
    pub(super) name: String,
    pub(super) mime: String,
    /// Whether its bytes are a PNG, JPEG, WebP or GIF, which the apps draw.
    pub(super) picture: bool,
    pub(super) data: Vec<u8>,
}

#[async_trait]
impl Tool for AttachFileTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        "Send the user a file in this chat, kept with it. A PNG, JPEG, WebP or GIF shows in your reply as a picture they can open full size; any other file, such as a PDF, zip, CSV or APK, shows as a file they can open or save. Give exactly one source: `path`, the absolute path of a file on this server, such as a screenshot a headless browser saved or a login QR code a command wrote; or `url`, an http or https file to download. Up to 100 MiB. `name` sets the name the user sees. For pictures on the web the user only needs to look at, send_image is lighter."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Absolute path of the file on this server" },
                "url": { "type": "string", "description": "http or https URL of the file" },
                "name": { "type": "string", "description": "Name to show, such as 'report.pdf'; taken from the source when left out" },
                "caption": { "type": "string", "maxLength": MAX_CAPTION }
            },
            "additionalProperties": false
        })
    }
    fn timeout_secs(&self) -> Option<u64> {
        Some(300)
    }
    fn humanize(&self, args: &Value) -> String {
        // Apps that do not know this tool show only this line, so it names
        // the file.
        match shown_name(args) {
            Some(name) => format!("Sending {name}…"),
            None => "Sending a file…".into(),
        }
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let source = match source(&ctx.args) {
            Ok(source) => source,
            Err(message) => return Ok(ToolResult::failure(ctx.tool_call_id, message)),
        };
        let loaded = match load(source).await {
            Ok(loaded) => loaded,
            Err(error) => {
                return Ok(ToolResult::failure(
                    ctx.tool_call_id,
                    format!("Could not get the file: {error:#}"),
                ));
            }
        };
        let attachment = match attachment(text(&ctx.args, "name"), loaded) {
            Ok(attachment) => attachment,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, format!("{error:#}"))),
        };

        let caption: String = text(&ctx.args, "caption")
            .unwrap_or("")
            .chars()
            .take(MAX_CAPTION)
            .collect();
        let id = self
            .user
            .save_file(
                self.session_id,
                &attachment.name,
                &attachment.mime,
                &attachment.data,
            )
            .await
            .context("could not keep the file with the chat")?;
        let output = output(&id, &attachment, &caption);
        Ok(ToolResult::success(ctx.tool_call_id, output.to_string()))
    }
}

/// The one source the arguments name, or why they do not.
pub(super) fn source(args: &Value) -> Result<Source<'_>, &'static str> {
    match (text(args, "path"), text(args, "url")) {
        (Some(path), None) if Path::new(path).is_absolute() => Ok(Source::Path(Path::new(path))),
        (Some(_), None) => Err("Give `path` as an absolute path on the server."),
        (None, Some(url)) => Ok(Source::Url(url)),
        _ => Err("Give exactly one source: `path` or `url`."),
    }
}

/// The name the user will see, from `name` or the end of `path` or `url`.
fn shown_name(args: &Value) -> Option<String> {
    let given = text(args, "name")
        .or_else(|| text(args, "path"))
        .or_else(|| text(args, "url").map(|url| url.split(['?', '#']).next().unwrap_or(url)))?;
    let name = clean_name(given);
    (name != "file").then_some(name)
}

/// Reads at most `MAX_FILE` bytes from `source`.
pub(super) async fn load(source: Source<'_>) -> Result<Loaded> {
    match source {
        Source::Path(path) => {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(Loaded {
                name,
                mime: None,
                data: read_file(path).await?,
            })
        }
        Source::Url(url) => {
            let fetched = fetch::fetch_at_most(url, MAX_FILE).await?;
            Ok(Loaded {
                name: fetched.name,
                mime: fetched.content_type,
                data: fetched.data,
            })
        }
    }
}

/// Reads the regular file at `path`, if it is at most `MAX_FILE` bytes.
async fn read_file(path: &Path) -> Result<Vec<u8>> {
    let meta = tokio::fs::metadata(path)
        .await
        .with_context(|| format!("cannot read {}", path.display()))?;
    ensure!(meta.is_file(), "{} is not a file", path.display());
    ensure!(meta.len() <= MAX_FILE, too_large());

    // The file may grow after the check, so the read stops past the cap too.
    let file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("cannot read {}", path.display()))?;
    let mut data = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut data).await?;
    ensure!(data.len() as u64 <= MAX_FILE, too_large());
    Ok(data)
}

fn too_large() -> String {
    format!("the file is larger than {} MiB", MAX_FILE >> 20)
}

/// `loaded` named `name`, or as its source names it, and typed. A picture
/// is known by its bytes whatever the name says, and gets the extension its
/// type has; any other file never claims to be a picture.
pub(super) fn attachment(name: Option<&str>, loaded: Loaded) -> Result<Attachment> {
    ensure!(!loaded.data.is_empty(), "The file is empty.");

    let name = clean_name(name.unwrap_or(&loaded.name));

    if let Some(mime) = image_mime(&loaded.data) {
        return Ok(Attachment {
            name: picture_name(&name, mime),
            mime: mime.to_owned(),
            picture: true,
            data: loaded.data,
        });
    }

    let mime = loaded
        .mime
        .map(|mime| mime.split(';').next().unwrap_or("").trim().to_owned())
        .filter(|mime| mime.contains('/') && mime != "application/octet-stream")
        .unwrap_or_else(|| mime_for(&name, &loaded.data).to_owned());
    let mime = if mime.starts_with("image/") {
        "application/octet-stream".to_owned()
    } else {
        mime
    };
    Ok(Attachment {
        name,
        mime,
        picture: false,
        data: loaded.data,
    })
}

/// `name` with the extension a picture of type `mime` has.
fn picture_name(name: &str, mime: &str) -> String {
    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        _ => "webp",
    };
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    let stem = if stem == "file" { "image" } else { stem };
    format!("{stem}.{extension}")
}

/// The result the apps draw: a picture as `send_image` and `image_gen`
/// return one, any other file as `send_file` does.
pub(super) fn output(id: &str, attachment: &Attachment, caption: &str) -> Value {
    let file = json!({
        "id": id,
        "name": attachment.name,
        "mime": attachment.mime,
        "size": attachment.data.len(),
    });

    if attachment.picture {
        return json!({
            "action": "send_image",
            "images": [{ "file": file, "caption": caption }],
        });
    }

    json!({ "action": "send_file", "file": file, "caption": caption })
}

#[cfg(test)]
#[path = "../tests/tools_attach_file.rs"]
mod tests;
