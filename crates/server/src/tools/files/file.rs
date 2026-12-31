//! `send_file`: takes a file from the chat, a device, the web, base64 or a
//! Fastmail attachment, and sends it to the user in the chat, or saves it on
//! a device when `to` says where.
//!
//! Sent to the user, a picture comes back in the shape `send_image` uses and
//! any other file in the shape `send_file` always used, so the apps draw a
//! picture inline and anything else as a file card. Saved on the server, it
//! stays inside the workspace and runs without asking, like commands there.
//! Saved on the Mac, it shows the user a card and runs only once they allow
//! it, unless they allowed saves on the Mac in this chat or always
//! ([`crate::apps::permissions::mac_saves_free`]).

use crate::tools::{
    args::text,
    connect::keep_alive,
    devices::{Devices, Need, Target},
    files::{
        Here, Loaded, MAX_CAPTION, MAX_FILE, attachment, clean_name, fastmail_attachment,
        is_picture, kept, load, output, read_on_mac, server_target, write_new,
    },
};
use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    apps::permissions::{ApprovalPayload, Approved, Asked, Asker, DENIED, SKIPPED, shown_url},
    protocol::{
        Approval, ApprovalField, FileRef,
        desktop::{FileBytes, MAX_SAVE_FILE, Reply, Request, SavedFile},
    },
};
use anyhow::Context;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;
use uuid::Uuid;

pub(crate) const NAME: &str = "send_file";

/// The card's app and action for a save on the Mac.
pub(crate) const APP_NAME: &str = "Mac";
pub(crate) const ACTION: &str = "save a file";

/// How long the Mac may take to write a file and answer.
const MAC_WAIT: Duration = Duration::from_secs(2 * 60);
/// How long a call may take, not counting a card's wait.
const TIME_LIMIT: Duration = Duration::from_secs(7 * 60);

/// Why a file did not come in time.
const TIMED_OUT: &str = "The file took too long to load.";

/// Where the file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source<'a> {
    /// A file kept with the chat, such as an attachment a tool returned.
    Kept(&'a str),
    /// A file on a device; `None` is the default device.
    Device {
        device: Option<&'a str>,
        path: &'a Path,
    },
    /// A URL or base64, which the server gets itself.
    Here(Here<'a>),
    /// A Fastmail attachment, by its email and blob.
    Fastmail {
        account: Option<&'a str>,
        email_id: &'a str,
        blob_id: &'a str,
    },
}

impl Source<'_> {
    /// Whether the call has the file's text itself, to read.
    pub(crate) fn is_written_out(self) -> bool {
        matches!(self, Self::Here(Here::Text(_)))
    }
}

/// The arguments of `source` that each name one.
const SOURCES: &[&str] = &["file_id", "path", "url", "data_base64", "text", "email_id"];

/// The one source the call names, in `source` or, as older calls gave it,
/// among its own arguments.
pub(crate) fn source(args: &Value) -> Result<Source<'_>, &'static str> {
    let given = args
        .get("source")
        .filter(|source| source.is_object())
        .unwrap_or(args);
    let named: Vec<(&str, &str)> = SOURCES
        .iter()
        .filter_map(|&key| text(given, key).map(|value| (key, value)))
        .collect();
    let [(key, value)] = named[..] else {
        return Err(
            "Give `source` exactly one of: `file_id`, `path` (with `device` for a file on \
             another device), `url`, `data_base64`, `text`, or `email_id` with `blob_id`.",
        );
    };

    Ok(match key {
        "file_id" => Source::Kept(value),
        "path" => Source::Device {
            device: text(given, "device"),
            path: Path::new(value),
        },
        "url" => Source::Here(Here::Url(value)),
        "data_base64" => Source::Here(Here::Base64 {
            data: value,
            mime: text(given, "mime"),
        }),
        "text" => Source::Here(Here::Text(value)),
        _ => Source::Fastmail {
            account: text(given, "account"),
            email_id: value,
            blob_id: text(given, "blob_id").ok_or("Give `blob_id` with `email_id`.")?,
        },
    })
}

/// Where to save the file, when not to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct To<'a> {
    /// `None` is the default device.
    pub(crate) device: Option<&'a str>,
    /// The file's path there; on the server a folder or none is fine.
    pub(crate) path: Option<&'a str>,
    pub(crate) overwrite: bool,
}

/// Where the call saves the file, or `None` to send it to the user.
pub(crate) fn to(args: &Value) -> Option<To<'_>> {
    match args.get("to")? {
        Value::String(path) => Some(To {
            device: None,
            path: Some(path.trim()).filter(|path| !path.is_empty()),
            overwrite: false,
        }),
        to @ Value::Object(_) => Some(To {
            device: text(to, "device"),
            path: text(to, "path"),
            overwrite: to.get("overwrite").and_then(Value::as_bool) == Some(true),
        }),
        _ => None,
    }
}

/// The card the user allows a save on the Mac on.
pub(crate) fn card(source: Source<'_>, path: &Path, overwrite: bool) -> Approval {
    let field = |label: &str, value: String| ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    };
    let from = match source {
        Source::Kept(_) => "A file in this chat".to_owned(),
        Source::Here(Here::Url(url)) => shown_url(url),
        Source::Here(Here::Path(path)) | Source::Device { path, .. } => {
            format!("The server's {}", path.display())
        }
        Source::Fastmail { .. } => "An email attachment".to_owned(),
        Source::Here(Here::Base64 { .. } | Here::Text(_)) => "A file Thingy made".to_owned(),
    };
    let mut fields = vec![
        field("Save", clean_name(&path.to_string_lossy())),
        field("To", path.display().to_string()),
        field("From", from),
    ];

    if overwrite {
        fields.push(field(
            "Replaces",
            "The file there, if there is one".to_owned(),
        ));
    }

    Approval {
        app: APP_NAME.to_owned(),
        action: ACTION.to_owned(),
        fields,
        arguments: String::new(),
    }
}

pub(crate) struct SendFileTool {
    user: Arc<User>,
    session_id: Uuid,
    devices: Arc<Devices>,
    /// The call the user just allowed, which saves on the Mac.
    approved: Approved,
    /// Saves on the Mac run without asking: the user allowed them in this chat or always.
    saves_free: bool,
    /// Waits for a card's answer in place of stopping the turn, for an agent's calls.
    asker: Option<Arc<dyn Asker>>,
    /// Whether a web page the model writes opens beside the chat by itself.
    opens_pages: bool,
    description: String,
}

impl SendFileTool {
    pub(crate) fn new(
        user: Arc<User>,
        session_id: Uuid,
        devices: Arc<Devices>,
        approved: Approved,
        saves_free: bool,
    ) -> Self {
        let description = format!(
            "Send the user any file or picture you can get, in this chat, or save one on a \
             device with `to`. Never say you cannot send one, and never describe a picture the \
             user asked to see: send it. A PNG, JPEG, WebP or GIF shows as a picture they can \
             open full size; any other file, such as a PDF, zip, CSV or APK, as a file they can \
             open or save. Use it whenever the user asks you to send, give or share a file, \
             rather than emailing it. `source` is exactly one of: `file_id`, the id a tool \
             result in this chat gave for a file it kept, such as an attachment or a \
             screenshot; `path`, a file on a device, with `device` for one other than the \
             default; `url`, an http or https file, such as the s3url GMAIL_GET_ATTACHMENT \
             returns; `text`, the content of a text file you write, such as a web page, with its \
             `name`; `data_base64`, the bytes as base64 (with `mime` when known); or \
             `email_id` with `blob_id` (and `account` when the FASTMAIL tools take one) for a \
             Fastmail attachment. Leave out `to` to send it to the user. With `to`, it saves the \
             file instead: `to.device` as for commands, `to.path` where. An existing file is \
             kept unless `to.overwrite`, which only the user may ask for. Up to 100 MiB; one \
             file per call. For pictures on the web the user only needs to look at, send_image \
             is lighter. {}",
            devices.describe(
                "use",
                "On the server a relative path is inside /data/workspace, and a save goes only \
                 inside it (ending in / for a folder; default files/ with the file's own name), \
                 without asking.",
                "On the Mac ~ is the home folder, files go up to 15 MiB, and a save's `to.path` \
                 is the full path of the new file, such as ~/Documents/a.pdf (missing folders \
                 are made); a save shows the user a card and runs once they allow it, unless they \
                 allowed saves on the Mac.",
            )
        );

        Self {
            user,
            session_id,
            devices,
            approved,
            saves_free,
            asker: None,
            opens_pages: false,
            description,
        }
    }

    /// The tool for an agent: a save that asks waits for `asker`'s answer.
    pub(crate) fn waiting_for(mut self, asker: Arc<dyn Asker>) -> Self {
        self.asker = Some(asker);
        self
    }

    /// The tool for a turn whose pages open by themselves. A page runs scripts that reach the
    /// internet, so a turn on text anyone can send never gets this.
    pub(crate) fn opening_pages(mut self, opens: bool) -> Self {
        self.opens_pages = opens;
        self
    }
}

#[async_trait]
impl Tool for SendFileTool {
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
                "source": {
                    "type": "object",
                    "description": "Where the file comes from: exactly one of file_id, path, url, text, data_base64, or email_id with blob_id.",
                    "properties": {
                        "file_id": { "type": "string", "description": "Id of a file a tool result in this chat kept" },
                        "path": { "type": "string", "description": "Path of a file on a device" },
                        "device": { "type": "string", "description": "The device path is on: a device's name, or mac. Default the server" },
                        "url": { "type": "string", "description": "http or https URL of the file" },
                        "text": { "type": "string", "description": "The whole content of a text file you write; give `name` with its extension, such as 'Trip plan.html'" },
                        "data_base64": { "type": "string", "description": "The file's bytes as base64, or a data: URL" },
                        "mime": { "type": "string", "description": "Type of data_base64, such as 'image/png'" },
                        "email_id": { "type": "string", "description": "Fastmail email id the attachment belongs to" },
                        "blob_id": { "type": "string", "description": "The Fastmail attachment's blobId" },
                        "account": { "type": "string", "description": "The Fastmail account the email is in" }
                    },
                    "additionalProperties": false
                },
                "to": {
                    "type": "object",
                    "description": "Save it on a device instead of sending it to the user.",
                    "properties": {
                        "device": { "type": "string", "description": "A device's name, or mac. Default the server" },
                        "path": { "type": "string", "description": "Where: on the Mac the new file's full path, such as ~/Documents/a.pdf; on the server inside /data/workspace, such as hsbc/ or hsbc/a.pdf" },
                        "overwrite": { "type": "boolean", "description": "Replace a file already there. Default false; only when the user asked." }
                    },
                    "additionalProperties": false
                },
                "name": { "type": "string", "description": "Name to show or save under, such as 'report.pdf'; taken from the source when left out" },
                "caption": { "type": "string", "maxLength": MAX_CAPTION }
            },
            "required": ["source"],
            "additionalProperties": false
        })
    }

    /// None when a card may wait inside the call: [`Self::execute`] then times the work alone.
    fn timeout_secs(&self) -> Option<u64> {
        match self.asker {
            Some(_) => None,
            None => Some(TIME_LIMIT.as_secs()),
        }
    }

    fn humanize(&self, args: &Value) -> String {
        // Apps that do not know this tool show only this line, so it names
        // the file.
        match to(args) {
            Some(to) => {
                let place = self.devices.place(to.device);
                match to.path {
                    Some(path) => format!("Saving {path} {place}"),
                    None => format!("Saving a file {place}"),
                }
            }
            None => match shown_name(args) {
                Some(name) => match source(args)
                    .ok()
                    .filter(|&src| self.writes_page(src))
                    .and_then(|_| page_title(&name))
                {
                    Some(title) => format!("Showing {title}…"),
                    None => format!("Sending {name}…"),
                },
                None => "Sending a file…".into(),
            },
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let source = match source(&ctx.args) {
            Ok(source) => source,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        match to(&ctx.args) {
            None => match timeout(TIME_LIMIT, self.send(&ctx, source)).await {
                Ok(sent) => sent,
                Err(_) => Ok(ToolResult::failure(id, TIMED_OUT)),
            },
            Some(to) => Ok(self.save(&ctx, source, to).await),
        }
    }
}

impl SendFileTool {
    /// Sends the file to the user in the chat.
    async fn send(&self, ctx: &ToolContext<'_>, source: Source<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let caption: String = text(&ctx.args, "caption")
            .unwrap_or("")
            .chars()
            .take(MAX_CAPTION)
            .collect();

        if let Source::Kept(file_id) = source {
            let Some(file) = self.user.kept_file(self.session_id, file_id).await? else {
                return Ok(ToolResult::failure(
                    id,
                    format!("No file {file_id} is kept in this chat."),
                ));
            };
            return Ok(ToolResult::success(
                id,
                output(&file, is_picture(&file.mime), &caption).to_string(),
            ));
        }

        let loaded = match self.load(ctx, source, MAX_FILE).await {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let attachment = match attachment(shown_arg(&ctx.args), loaded) {
            Ok(attachment) => attachment,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };

        // Only a page the model built opens by itself: one from an email, the web or the user's
        // Mac waits for a click.
        let opens = self.writes_page(source) && attachment.mime == "text/html";
        let file_id = self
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
            id: file_id,
            name: attachment.name,
            mime: attachment.mime,
            size: u64::try_from(attachment.data.len())?,
        };
        let mut sent = output(&file, attachment.picture, &caption);

        if opens {
            sent["file"]["opens"] = json!(true);
        }

        Ok(ToolResult::success(id, sent.to_string()))
    }

    /// Saves the file on the device `to` names.
    async fn save(&self, ctx: &ToolContext<'_>, source: Source<'_>, to: To<'_>) -> ToolResult {
        let id = ctx.tool_call_id;

        match self.devices.resolve(to.device, Need::Act) {
            Ok(Target::Server) => self.save_on_server(ctx, source, to).await,
            Ok(Target::Mac(desktop)) => self.save_on_mac(ctx, desktop, source, to).await,
            Err(reason) => ToolResult::failure(id, reason),
        }
    }

    async fn load_in_time(
        &self,
        ctx: &ToolContext<'_>,
        source: Source<'_>,
        max: u64,
    ) -> Result<Loaded, String> {
        timeout(TIME_LIMIT, self.load(ctx, source, max))
            .await
            .unwrap_or_else(|_| Err(TIMED_OUT.to_owned()))
    }

    async fn save_on_server(
        &self,
        ctx: &ToolContext<'_>,
        source: Source<'_>,
        to: To<'_>,
    ) -> ToolResult {
        let id = ctx.tool_call_id;
        let loaded = match self.load_in_time(ctx, source, MAX_FILE).await {
            Ok(loaded) => loaded,
            Err(reason) => return ToolResult::failure(id, reason),
        };
        let name = shown_arg(&ctx.args).unwrap_or(&loaded.name);
        let target = match server_target(&self.devices.workspace, to.path, name) {
            Ok(target) => target,
            Err(reason) => return ToolResult::failure(id, reason),
        };

        if let Err(reason) = write_new(&target, &loaded.data, to.overwrite).await {
            return ToolResult::failure(id, reason);
        }

        ToolResult::success(
            id,
            format!(
                "Saved {} on the server ({} bytes).",
                target.display(),
                loaded.data.len()
            ),
        )
    }

    async fn save_on_mac(
        &self,
        ctx: &ToolContext<'_>,
        desktop: &Connection,
        source: Source<'_>,
        to: To<'_>,
    ) -> ToolResult {
        let id = ctx.tool_call_id;
        let mac = self.devices.mac_label();
        let Some(path) = to
            .path
            .map(Path::new)
            .filter(|path| path.is_absolute() || path.starts_with("~"))
        else {
            return ToolResult::failure(
                id,
                format!(
                    "Give `to.path`, the full path of the new file on {mac}, starting with / or \
                     ~/, such as ~/Documents/a.pdf."
                ),
            );
        };

        if let Source::Device { device, .. } = source
            && matches!(self.devices.resolve(device, Need::Read), Ok(Target::Mac(_)))
        {
            return ToolResult::failure(
                id,
                format!(
                    "The file is already on {mac}: copy it there with run_command, such as cp."
                ),
            );
        }

        if !self.saves_free && self.approved.take(NAME, id, &ctx.args).is_none() {
            let approval = card(source, path, to.overwrite);
            let Some(asker) = &self.asker else {
                return ToolResult::interrupt(id, Arc::new(ApprovalPayload { approval }));
            };

            match asker.ask(id, NAME, approval, ctx.cancel_token()).await {
                Asked::Allowed(_) => {}
                Asked::Denied => return ToolResult::success(id, DENIED),
                Asked::Skipped => return ToolResult::success(id, SKIPPED),
            }
        }

        let loaded = match self.load_in_time(ctx, source, MAX_SAVE_FILE).await {
            Ok(loaded) => loaded,
            Err(reason) => return ToolResult::failure(id, reason),
        };
        let request = Request::SaveFile {
            path: path.to_owned(),
            data: FileBytes(loaded.data),
            overwrite: to.overwrite,
        };
        let progress = format!("Saving the file on {mac}");

        match keep_alive(ctx, &progress, ask_once(desktop, &request, MAC_WAIT)).await {
            Ok(Reply::Saved(SavedFile { path, size })) => ToolResult::success(
                id,
                format!("Saved {} on {mac} ({size} bytes).", path.display()),
            ),
            Ok(Reply::Failed { reason, .. }) => {
                ToolResult::failure(id, format!("Not saved: {reason}"))
            }
            Ok(other) => {
                ToolResult::failure(id, format!("{mac} gave an unexpected answer: {other:?}."))
            }
            Err(MacError::Stopped) => ToolResult::failure(
                id,
                format!("The user stopped Thingy on {mac}, so the file was not saved."),
            ),
            Err(MacError::Lost(why)) => ToolResult::failure(
                id,
                format!(
                    "{mac} did not save the file ({why}). Thingy on the Mac may need an update \
                     to save files. Tell the user in one line, and do not send the file through \
                     a command instead."
                ),
            ),
        }
    }

    /// The bytes `source` names, at most `max`.
    pub(crate) async fn load(
        &self,
        ctx: &ToolContext<'_>,
        source: Source<'_>,
        max: u64,
    ) -> Result<Loaded, String> {
        let unread = |e: anyhow::Error| format!("Could not get the file: {e:#}");

        let loaded = match source {
            Source::Kept(file_id) => kept(&self.user, self.session_id, file_id, max).await?,
            Source::Here(here) => load(here).await.map_err(unread)?,
            Source::Device { device, path } => match self.devices.resolve(device, Need::Read)? {
                Target::Server => {
                    let path = self.on_server(path);
                    load(Here::Path(&path)).await.map_err(unread)?
                }
                Target::Mac(desktop) => read_on_mac(desktop, ctx, path).await?,
            },
            Source::Fastmail {
                account,
                email_id,
                blob_id,
            } => {
                let file = fastmail_attachment(&self.user, account, email_id, blob_id)
                    .await
                    .map_err(unread)?;
                Loaded {
                    name: file.name.unwrap_or_else(|| "attachment".to_owned()),
                    mime: file.mime,
                    data: file.data,
                }
            }
        };

        if loaded.data.len() as u64 > max {
            return Err(format!("The file is larger than {} MiB.", max >> 20));
        }

        Ok(loaded)
    }

    /// Whether `source` is written or built on the server in a turn whose pages open beside the chat.
    fn writes_page(&self, source: Source<'_>) -> bool {
        self.opens_pages
            && match source {
                Source::Here(Here::Text(_)) => true,
                Source::Device { device, .. } => {
                    matches!(self.devices.resolve(device, Need::Read), Ok(Target::Server))
                }
                _ => false,
            }
    }

    /// `path` on the server: as given when absolute, else inside the workspace.
    fn on_server(&self, path: &Path) -> PathBuf {
        match path.is_absolute() {
            true => path.to_owned(),
            false => self.devices.workspace.join(path),
        }
    }
}

/// The name the call gives the file, by `name` or, as older calls gave it, `filename`.
fn shown_arg(args: &Value) -> Option<&str> {
    text(args, "name").or_else(|| text(args, "filename"))
}

/// The name the user will see, from `name` or the end of the source's path or URL.
fn shown_name(args: &Value) -> Option<String> {
    let given = args.get("source").unwrap_or(args);
    let named = shown_arg(args)
        .or_else(|| text(given, "path"))
        .or_else(|| text(given, "url").map(|url| url.split(['?', '#']).next().unwrap_or(url)))?;
    let name = clean_name(named);
    (name != "file").then_some(name)
}

/// The title of an HTML page without its `.html` or `.htm` extension.
fn page_title(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let stem = stem.trim();
    (!stem.is_empty() && (ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")))
        .then_some(stem)
}
