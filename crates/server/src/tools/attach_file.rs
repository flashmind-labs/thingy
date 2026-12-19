//! Sends the user any file the assistant can get: one on the server's disk,
//! on the web, given as base64, on the user's Mac, or one a tool returned
//! and the chat kept. A picture comes back in the shape `send_image` uses
//! and any other file in the shape `send_file` uses, so the apps draw them
//! the same way: a picture inline, anything else as a file card.

use super::{
    args::text,
    connect::keep_alive,
    fetch,
    file::{clean_name, mime_for},
    image::image_mime,
};
use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    protocol::{
        FileRef,
        desktop::{Reply, Request},
    },
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

/// The tool's name, which the apps look for.
pub(crate) const NAME: &str = "attach_file";
/// The largest file it sends. The bytes are kept in one database row, so it
/// reads the whole file first.
pub(crate) const MAX_FILE: u64 = 100 * 1024 * 1024;
/// The longest caption kept.
const MAX_CAPTION: usize = 200;
/// How long the Mac may take to read a file and send it.
const MAC_WAIT: Duration = Duration::from_secs(2 * 60);

pub(crate) struct AttachFileTool {
    pub(crate) user: Arc<User>,
    pub(crate) session_id: Uuid,
    /// The user's Mac, when its app is connected and the turn may read it.
    pub(crate) desktop: Option<Connection>,
}

/// Where the file comes from, by which argument was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source<'a> {
    /// Bytes the server gets itself.
    Here(Here<'a>),
    /// A file already kept with the chat, such as a picture a tool returned.
    Kept(&'a str),
    /// A file on the user's Mac, read by its app.
    Mac(&'a Path),
}

/// A source the server reads without help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Here<'a> {
    Path(&'a Path),
    Url(&'a str),
    /// Base64, or a `data:` URL, with the type the model gave.
    Base64 {
        data: &'a str,
        mime: Option<&'a str>,
    },
}

/// The bytes read from a source, with what it says of their name and type.
#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) name: String,
    pub(crate) mime: Option<String>,
    pub(crate) data: Vec<u8>,
}

/// A checked file, ready to keep.
#[derive(Debug)]
pub(crate) struct Attachment {
    pub(crate) name: String,
    pub(crate) mime: String,
    /// Whether its bytes are a PNG, JPEG, WebP or GIF, which the apps draw.
    pub(crate) picture: bool,
    pub(crate) data: Vec<u8>,
}

/// What the model reads of the tool, without the user's Mac files.
const DESCRIPTION: &str = "Send the user any file or picture you can get, in this chat. Never say you cannot send one, and never describe a picture the user asked to see: send it. A PNG, JPEG, WebP or GIF shows as a picture they can open full size; any other file, such as a PDF, zip, CSV or APK, shows as a file they can open or save. Give exactly one source: `file_id`, the id a tool result gives for a picture or file it returned, such as a screenshot; `path`, the absolute path of a file on this server, such as one a command wrote; `url`, an http or https file to download; or `data_base64`, the file's bytes as base64 (with `name`, and `mime` when known). Up to 100 MiB. `name` sets the name the user sees. For pictures on the web the user only needs to look at, send_image is lighter. To put a file on the server for server_run_command use server_save_file.";

/// The same, with files on the user's Mac.
const DESCRIPTION_WITH_MAC: &str = "Send the user any file or picture you can get, in this chat. Never say you cannot send one, and never describe a picture the user asked to see: send it. A PNG, JPEG, WebP or GIF shows as a picture they can open full size; any other file, such as a PDF, zip, CSV or APK, shows as a file they can open or save. Give exactly one source: `file_id`, the id a tool result gives for a picture or file it returned, such as a screenshot; `path`, the absolute path of a file on this server, such as one a command wrote; `url`, an http or https file to download; `data_base64`, the file's bytes as base64 (with `name`, and `mime` when known); or `mac_path`, a file on the user's Mac, such as ~/Desktop/report.pdf, read by Thingy on the Mac (up to 15 MiB). Up to 100 MiB. `name` sets the name the user sees. For pictures on the web the user only needs to look at, send_image is lighter. To save a file on the Mac use mac_save_file; to put one on the server for server_run_command use server_save_file.";

#[async_trait]
impl Tool for AttachFileTool {
    fn name(&self) -> &str {
        NAME
    }
    fn description(&self) -> &str {
        if self.desktop.is_some() {
            DESCRIPTION_WITH_MAC
        } else {
            DESCRIPTION
        }
    }
    fn parameters(&self) -> Value {
        let mut parameters = json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Absolute path of the file on this server" },
                "url": { "type": "string", "description": "http or https URL of the file" },
                "file_id": { "type": "string", "description": "Id of a file a tool result in this chat kept" },
                "data_base64": { "type": "string", "description": "The file's bytes as base64, or a data: URL" },
                "mime": { "type": "string", "description": "Type of data_base64, such as 'image/png'" },
                "mac_path": { "type": "string", "description": "Path of a file on the user's Mac; ~ is their home folder" },
                "name": { "type": "string", "description": "Name to show, such as 'report.pdf'; taken from the source when left out" },
                "caption": { "type": "string", "maxLength": MAX_CAPTION }
            },
            "additionalProperties": false
        });

        // Without the user's Mac files, the model is not offered them.
        if self.desktop.is_none()
            && let Some(properties) = parameters["properties"].as_object_mut()
        {
            properties.remove("mac_path");
        }

        parameters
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
        let caption: String = text(&ctx.args, "caption")
            .unwrap_or("")
            .chars()
            .take(MAX_CAPTION)
            .collect();

        let loaded = match source {
            Source::Kept(id) => {
                let Some(file) = self.user.kept_file(self.session_id, id).await? else {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        format!("No file {id} is kept in this chat."),
                    ));
                };
                let output = output(&file, is_picture(&file.mime), &caption);
                return Ok(ToolResult::success(ctx.tool_call_id, output.to_string()));
            }
            Source::Mac(path) => match read_on_mac(self.desktop.as_ref(), &ctx, path).await {
                Ok(loaded) => loaded,
                Err(reason) => return Ok(ToolResult::failure(ctx.tool_call_id, reason)),
            },
            Source::Here(here) => match load(here).await {
                Ok(loaded) => loaded,
                Err(error) => {
                    return Ok(ToolResult::failure(
                        ctx.tool_call_id,
                        format!("Could not get the file: {error:#}"),
                    ));
                }
            },
        };
        let attachment = match attachment(text(&ctx.args, "name"), loaded) {
            Ok(attachment) => attachment,
            Err(error) => return Ok(ToolResult::failure(ctx.tool_call_id, format!("{error:#}"))),
        };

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
        let file = FileRef {
            id,
            name: attachment.name,
            mime: attachment.mime,
            size: u64::try_from(attachment.data.len())?,
        };
        let output = output(&file, attachment.picture, &caption);
        Ok(ToolResult::success(ctx.tool_call_id, output.to_string()))
    }
}

/// Asks Thingy on the user's Mac, when `desktop` is connected, for the file at `path`.
pub(super) async fn read_on_mac(
    desktop: Option<&Connection>,
    ctx: &ToolContext<'_>,
    path: &Path,
) -> Result<Loaded, String> {
    let Some(desktop) = desktop else {
        return Err(
            "Thingy on the user's Mac is not connected, so files on the Mac cannot \
                    be read now. Tell the user to open Thingy on their Mac and ask again."
                .to_owned(),
        );
    };
    let request = Request::ReadFile {
        path: path.to_owned(),
    };
    let asked = keep_alive(
        ctx,
        "Reading the file on the Mac",
        ask_once(desktop, &request, MAC_WAIT),
    )
    .await;

    match asked {
        Ok(Reply::File(file)) => Ok(Loaded {
            name: file.name,
            mime: None,
            data: file.data,
        }),
        Ok(Reply::Failed { reason, .. }) => Err(reason),
        Ok(other) => Err(format!("The Mac gave an unexpected answer: {other:?}.")),
        Err(MacError::Stopped) => {
            Err("The user stopped Thingy on their Mac, so the file was not read.".to_owned())
        }
        Err(MacError::Lost(why)) => Err(format!(
            "The Mac did not send the file ({why}). Thingy on the Mac may need an update \
             to send files. Tell the user in one line."
        )),
    }
}

/// The arguments that each name a source.
const SOURCES: &[&str] = &["path", "url", "file_id", "data_base64", "mac_path"];

/// The one source the arguments name, or why they do not.
pub(super) fn source(args: &Value) -> Result<Source<'_>, &'static str> {
    let given: Vec<(&str, &str)> = SOURCES
        .iter()
        .filter_map(|&key| text(args, key).map(|value| (key, value)))
        .collect();
    let [(key, value)] = given[..] else {
        return Err(
            "Give exactly one source: `file_id`, `path`, `url`, `data_base64` or `mac_path`.",
        );
    };

    match key {
        "path" if Path::new(value).is_absolute() => Ok(Source::Here(Here::Path(Path::new(value)))),
        "path" => Err("Give `path` as an absolute path on the server."),
        "url" => Ok(Source::Here(Here::Url(value))),
        "data_base64" => Ok(Source::Here(Here::Base64 {
            data: value,
            mime: text(args, "mime"),
        })),
        "mac_path" => Ok(Source::Mac(Path::new(value))),
        _ => Ok(Source::Kept(value)),
    }
}

/// The name the user will see, from `name` or the end of `path` or `url`.
fn shown_name(args: &Value) -> Option<String> {
    let given = text(args, "name")
        .or_else(|| text(args, "path"))
        .or_else(|| text(args, "mac_path"))
        .or_else(|| text(args, "url").map(|url| url.split(['?', '#']).next().unwrap_or(url)))?;
    let name = clean_name(given);
    (name != "file").then_some(name)
}

/// Reads at most `MAX_FILE` bytes from `source`.
pub(super) async fn load(source: Here<'_>) -> Result<Loaded> {
    match source {
        Here::Path(path) => {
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
        Here::Base64 { data, mime } => decode(data, mime),
        Here::Url(url) => {
            let fetched = fetch::fetch_at_most(url, MAX_FILE).await?;
            Ok(Loaded {
                name: fetched.name,
                mime: fetched.content_type,
                data: fetched.data,
            })
        }
    }
}

/// The bytes of base64 `data`, or of a `data:` URL, typed as it says or as `mime`.
fn decode(data: &str, mime: Option<&str>) -> Result<Loaded> {
    let (mime, data) = match data
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
    {
        Some((typed, data)) => (Some(typed), data),
        None => (mime, data),
    };
    let data: String = data.split_whitespace().collect();
    ensure!(data.len() as u64 / 4 * 3 <= MAX_FILE, too_large());
    let data = STANDARD
        .decode(data)
        .context("data_base64 is not valid base64")?;
    Ok(Loaded {
        name: String::new(),
        mime: mime.map(str::to_owned),
        data,
    })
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
pub(crate) fn attachment(name: Option<&str>, loaded: Loaded) -> Result<Attachment> {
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
        name: with_extension(name, &mime),
        mime,
        picture: false,
        data: loaded.data,
    })
}

/// `name` with the extension its type takes when it has none, so the file
/// opens in the right app once saved: a PDF named by an ID gets `.pdf`.
pub(crate) fn with_extension(name: String, mime: &str) -> String {
    let has_extension = name
        .rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && !ext.contains(' '));

    if has_extension {
        return name;
    }

    match usual_extension(mime) {
        Some(ext) => format!("{name}.{ext}"),
        None => name,
    }
}

/// The usual extension of `mime`: common types by name, as the type library
/// lists some in alphabetical order (plain text first as `asm`).
fn usual_extension(mime: &str) -> Option<&'static str> {
    let common = match mime {
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        "text/markdown" => "md",
        "text/calendar" => "ics",
        "application/json" => "json",
        "application/zip" => "zip",
        "application/msword" => "doc",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "video/mp4" => "mp4",
        "image/jpeg" => "jpg",
        _ => return mime_guess::get_mime_extensions_str(mime)?.first().copied(),
    };
    Some(common)
}

/// Whether `mime` is a type the apps draw as a picture.
fn is_picture(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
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

/// The result the apps draw: a picture as `send_image` returns one, any
/// other file as `send_file` does.
pub(super) fn output(file: &FileRef, picture: bool, caption: &str) -> Value {
    let file = json!({
        "id": file.id,
        "name": file.name,
        "mime": file.mime,
        "size": file.size,
    });

    if picture {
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
