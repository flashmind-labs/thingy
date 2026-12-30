//! Getting a file's bytes and keeping them, for `send_file`, `read_file` and
//! the files app tools return: from the server's disk, the web, base64, the
//! user's Mac, a Fastmail attachment or a file kept with the chat; and
//! writing one into the server's workspace.

pub(crate) mod documents;
pub(crate) mod file;
pub(crate) mod read_file;

use super::{cards::image::image_mime, connect::keep_alive, fetch};
use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    protocol::{
        FileRef,
        desktop::{Reply, Request},
    },
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    tools::mcp::{McpContent, McpToolCallResult},
    types::tool::ToolContext,
};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{
    path::{Component, Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

/// The tool that sent the user files before `send_file` took its sources,
/// still in older chats.
pub(crate) const NAME: &str = "attach_file";
/// The largest file it sends. The bytes are kept in one database row, so it
/// reads the whole file first.
pub(crate) const MAX_FILE: u64 = 100 * 1024 * 1024;
/// The longest caption kept.
pub(super) const MAX_CAPTION: usize = 200;
/// How long the Mac may take to read a file and send it.
const MAC_WAIT: Duration = Duration::from_secs(2 * 60);

/// A source the server reads without help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Here<'a> {
    Path(&'a Path),
    Url(&'a str),
    /// Base64, or a `data:` URL, with the type the model gave.
    Base64 {
        data: &'a str,
        mime: Option<&'a str>,
    },
    /// What the file says, as the model writes it.
    Text(&'a str),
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

/// Asks Thingy on the user's Mac for the file at `path`.
pub(super) async fn read_on_mac(
    desktop: &Connection,
    ctx: &ToolContext<'_>,
    path: &Path,
) -> Result<Loaded, String> {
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
        Here::Text(text) => Ok(Loaded {
            name: String::new(),
            mime: None,
            data: text.as_bytes().to_vec(),
        }),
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
pub(super) async fn read_file(path: &Path) -> Result<Vec<u8>> {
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
pub(crate) fn is_picture(mime: &str) -> bool {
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
/// other file as `send_file` does. A picture names its file as well, so an
/// app released before `send_file` sent pictures still shows it, as a file.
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
            "file": file,
        });
    }

    json!({ "action": "send_file", "file": file, "caption": caption })
}

/// Where a file saved on the server goes when the call names no folder,
/// inside the workspace.
const SERVER_FOLDER: &str = "files";

/// The bytes of `file_id`, kept with chat `chat`, if at most `max`.
pub(super) async fn kept(
    user: &User,
    chat: Uuid,
    file_id: &str,
    max: u64,
) -> Result<Loaded, String> {
    let gone = || format!("No file {file_id} is kept in this chat.");
    let unread = |e: anyhow::Error| format!("Could not read the file: {e:#}");

    let file = user
        .kept_file(chat, file_id)
        .await
        .map_err(unread)?
        .ok_or_else(gone)?;

    if file.size > max {
        return Err(format!("The file is larger than {} MiB.", max >> 20));
    }

    let read_len = if file.size == 0 {
        max.saturating_add(1)
    } else {
        file.size
    };
    let part = user
        .file_part(file_id, 0, read_len)
        .await
        .map_err(unread)?
        .ok_or_else(gone)?;

    if part.data.len() as u64 > max {
        return Err(format!("The file is larger than {} MiB.", max >> 20));
    }

    if file.size > 0 && part.data.len() as u64 != file.size {
        return Err(format!("Could not read all of {file_id}."));
    }

    Ok(Loaded {
        name: file.name,
        mime: Some(file.mime),
        data: part.data,
    })
}

/// Where on the server to save a file named `name`: inside `workspace`, at
/// `path` relative to it or absolute within it; a `path` ending in `/`, or
/// none, names a folder. Anywhere else is refused.
pub(super) fn server_target(
    workspace: &Path,
    path: Option<&str>,
    name: &str,
) -> Result<PathBuf, String> {
    let target = match path {
        None => workspace.join(SERVER_FOLDER).join(clean_name(name)),
        Some(path) if path.ends_with('/') => workspace.join(path).join(clean_name(name)),
        Some(path) => workspace.join(path),
    };
    let inside = target.starts_with(workspace)
        && !target.components().any(|part| part == Component::ParentDir);

    match inside {
        true => Ok(target),
        false => Err(format!(
            "Give `path` inside {}, such as files/statement.pdf.",
            workspace.display()
        )),
    }
}

/// Writes `data` at `path`, making its folders; an existing file only when `overwrite`.
pub(super) async fn write_new(path: &Path, data: &[u8], overwrite: bool) -> Result<(), String> {
    let shown = path.display();

    if let Some(folder) = path.parent() {
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|e| format!("Cannot make the folder {}: {e}.", folder.display()))?;
    }

    let mut options = tokio::fs::OpenOptions::new();
    options.write(true);
    match overwrite {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let mut file = options.open(path).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!(
            "{shown} already exists on the server and was left as it is. Give another \
             `path`, or set overwrite."
        ),
        _ => format!("Cannot save {shown} on the server: {e}."),
    })?;

    // A tokio file finishes writes in the background: flush waits for them.
    let written = match file.write_all(data).await {
        Ok(()) => file.flush().await,
        Err(e) => Err(e),
    };

    if let Err(e) = written {
        // A new file left half written is removed; a replaced one is already lost.
        if !overwrite {
            let _ = tokio::fs::remove_file(path).await;
        }
        return Err(format!("Cannot save {shown} on the server: {e}."));
    }

    Ok(())
}

/// The Fastmail attachment `blob_id` of `email_id` as the file itself, not its text.
pub(crate) async fn fastmail_attachment(
    user: &User,
    account: Option<&str>,
    email_id: &str,
    blob_id: &str,
) -> Result<McpFile> {
    let attachment = fastmail_file(user, account, email_id, blob_id)
        .await?
        .context("Fastmail only gives the file itself for PDFs and images")?;
    if attachment.data.len() as u64 > fetch::MAX_DOWNLOAD {
        bail!("the file is larger than {} MiB", fetch::MAX_DOWNLOAD >> 20);
    }

    Ok(attachment)
}

/// The Fastmail attachment `blob_id` of `email_id`; `None` when Fastmail answers with its
/// text only, as it does for files other than PDFs and images.
pub(crate) async fn fastmail_file(
    user: &User,
    account: Option<&str>,
    email_id: &str,
    blob_id: &str,
) -> Result<Option<McpFile>> {
    let args = json!({ "emailId": email_id, "blobId": blob_id, "format": "original" });
    let server = user.fastmail_server(account).await?;
    let result = user
        .call_mcp_content(&server, "read_attachment", args)
        .await?;
    Ok(attachment_in(result))
}

/// A file decoded from an MCP result.
#[derive(Debug, PartialEq)]
pub(crate) struct McpFile {
    pub(crate) name: Option<String>,
    pub(crate) mime: Option<String>,
    pub(crate) data: Vec<u8>,
}

/// The file in Fastmail's `read_attachment` result: a file block, or JSON text.
fn attachment_in(result: McpToolCallResult) -> Option<McpFile> {
    let mut text = String::new();

    for content in result.content {
        match content {
            McpContent::Blob(blob) => {
                return Some(McpFile {
                    name: None,
                    data: STANDARD.decode(&blob.data).ok()?,
                    mime: blob.mime_type,
                });
            }
            McpContent::Text(part) | McpContent::Other(part) => text.push_str(&part),
        }
    }

    let Value::Object(fields) = serde_json::from_str(&text).ok()? else {
        return None;
    };
    let field = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| fields.get(*key).and_then(Value::as_str))
    };
    let data = STANDARD.decode(field(&["data", "blob"])?).ok()?;
    Some(McpFile {
        name: field(&["name"]).map(str::to_owned),
        mime: field(&["mimeType", "type"]).map(str::to_owned),
        data,
    })
}

/// A name safe to show and to save under on the phone.
pub(crate) fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control()).take(120).collect();
    let cleaned = cleaned.trim().trim_start_matches('.');
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// The MIME type for a file with no usable one, from its extension or PDF magic bytes.
pub(super) fn mime_for(name: &str, data: &[u8]) -> &'static str {
    if data.starts_with(b"%PDF") {
        return "application/pdf";
    }

    let extension = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}
