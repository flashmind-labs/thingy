//! Saves a file on the user's Mac: `mac_save_file` takes the bytes from a
//! file kept with the chat, base64, a URL or a file on the server, and Thingy
//! on the Mac writes them at the path given.
//!
//! Every save shows the user a card and runs only once they allow it. Like
//! Homebrew it is outside the user's rules, so neither Always nor a turn's
//! Mac allow covers it, and a turn on untrusted text never saves.

use super::{
    args::text,
    attach_file::{Here, Loaded, MAX_FILE, Source, load, read_on_mac},
    connect::keep_alive,
    file::clean_name,
};
use crate::{
    account::user::User,
    app::desktop::{MacError, ask_once},
    apps::permissions::ApprovalPayload,
    protocol::{
        Approval, ApprovalField,
        desktop::{FileBytes, MAX_SAVE_FILE, Reply, Request, SavedFile},
    },
};
use anyhow::Result;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

pub(crate) const NAME: &str = "mac_save_file";

/// The card's app and action.
pub(crate) const APP_NAME: &str = "Mac";
pub(crate) const ACTION: &str = "save a file";

/// How long the Mac may take to write a file and answer.
const MAC_WAIT: Duration = Duration::from_secs(2 * 60);

/// Whether the turn may save on the Mac, and how.
pub(crate) enum MacAccess {
    Connected(Connection),
    /// Thingy on the Mac is not connected.
    NotConnected,
    /// The user does not let Thingy run commands or use files on the Mac.
    FilesOff,
    /// The user keeps Thingy to reading on the Mac.
    ReadOnly,
    /// The turn started from incoming text, such as an email.
    Untrusted,
}

pub(crate) struct SaveFileTool {
    pub(crate) user: Arc<User>,
    pub(crate) session_id: Uuid,
    pub(crate) mac: MacAccess,
    /// The call the user just allowed, which saves.
    pub(crate) approved: Option<String>,
}

/// One call's arguments.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Call<'a> {
    /// Where on the Mac; a leading `~` is the home folder.
    pub(super) path: &'a Path,
    pub(super) source: Source<'a>,
    pub(super) overwrite: bool,
}

/// The arguments that each name a source.
const SOURCES: &[&str] = &["file_id", "data_base64", "url", "server_path"];

impl<'a> TryFrom<&'a Value> for Call<'a> {
    type Error = &'static str;

    fn try_from(args: &'a Value) -> Result<Self, Self::Error> {
        let path = text(args, "path")
            .map(Path::new)
            .ok_or("Give `path`, where to save the file on the Mac, such as ~/Documents/a.pdf.")?;

        if !(path.is_absolute() || path.starts_with("~")) {
            return Err("Give `path` as a full path on the Mac, starting with / or ~/.");
        }

        let given: Vec<(&str, &str)> = SOURCES
            .iter()
            .filter_map(|&key| text(args, key).map(|value| (key, value)))
            .collect();
        let [(key, value)] = given[..] else {
            return Err(
                "Give exactly one source: `file_id`, `data_base64`, `url` or `server_path`.",
            );
        };
        let source = match key {
            "file_id" => Source::Kept(value),
            "data_base64" => Source::Here(Here::Base64 {
                data: value,
                mime: None,
            }),
            "url" => Source::Here(Here::Url(value)),
            _ if Path::new(value).is_absolute() => Source::Here(Here::Path(Path::new(value))),
            _ => return Err("Give `server_path` as an absolute path on the server."),
        };
        let overwrite = args.get("overwrite").and_then(Value::as_bool) == Some(true);

        Ok(Self {
            path,
            source,
            overwrite,
        })
    }
}

impl Call<'_> {
    /// The card the user allows the save on.
    pub(super) fn card(&self) -> Approval {
        let field = |label: &str, value: String| ApprovalField {
            label: label.to_owned(),
            value,
            item: None,
            email: None,
        };
        let from = match &self.source {
            Source::Kept(_) => "A file in this chat".to_owned(),
            Source::Here(Here::Url(url)) => (*url).to_owned(),
            Source::Here(Here::Path(path)) => format!("The server's {}", path.display()),
            Source::Here(Here::Base64 { .. }) | Source::Mac(_) => "A file Thingy made".to_owned(),
        };
        let mut fields = vec![
            field("Save", clean_name(&self.path.to_string_lossy())),
            field("To", self.path.display().to_string()),
            field("From", from),
        ];

        if self.overwrite {
            fields.push(field(
                "Replaces",
                "The file there, if there is one".to_owned(),
            ));
        }

        Approval {
            app: APP_NAME.to_owned(),
            action: ACTION.to_owned(),
            fields,
        }
    }
}

#[async_trait]
impl Tool for SaveFileTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Save a file on the user's Mac, such as an email attachment into ~/Documents. Give \
         `path`, the full path of the new file on the Mac (~ is their home folder; missing \
         folders are made), and exactly one source: `file_id`, the id a tool result in this \
         chat gave for a file it kept, such as an attachment; `data_base64`, the bytes as \
         base64; `url`, an https file to download; or `server_path`, an absolute path on this \
         server. Up to 15 MiB a file. An existing file is never replaced unless `overwrite` is \
         true, which only the user may ask for. Each save shows the user a card and runs once \
         they allow it. For several files, call it once per file."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Full path of the file to make on the Mac, such as ~/Documents/Finance/statement.pdf" },
                "file_id": { "type": "string", "description": "Id of a file a tool result in this chat kept" },
                "data_base64": { "type": "string", "description": "The file's bytes as base64, or a data: URL" },
                "url": { "type": "string", "description": "https URL of the file" },
                "server_path": { "type": "string", "description": "Absolute path of the file on this server" },
                "overwrite": { "type": "boolean", "description": "Replace a file already at path. Default false; only when the user asked." }
            },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(MAC_WAIT.as_secs() + 3 * 60)
    }

    fn humanize(&self, args: &Value) -> String {
        // Apps that do not know this tool show only this line.
        match text(args, "path") {
            Some(path) => format!("Saving {path} on the Mac"),
            None => "Saving a file on the Mac".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let call = match Call::try_from(&ctx.args) {
            Ok(call) => call,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let desktop = match &self.mac {
            MacAccess::Connected(desktop) => desktop,
            MacAccess::NotConnected => {
                return Ok(ToolResult::failure(
                    id,
                    "Thingy on the user's Mac is not connected, so nothing can be saved there \
                     now. Tell the user to open Thingy on their Mac and ask again.",
                ));
            }
            MacAccess::FilesOff => {
                return Ok(ToolResult::failure(
                    id,
                    "The user does not let Thingy use files on their Mac, so nothing can be \
                     saved there. Tell them in one line that it needs Run commands and use \
                     files, in Thingy's Settings.",
                ));
            }
            MacAccess::ReadOnly => {
                return Ok(ToolResult::failure(
                    id,
                    "The user keeps Thingy to reading on their Mac, so it does not save files \
                     there. Tell them in one line; they can change it in Settings, Apps, Mac.",
                ));
            }
            MacAccess::Untrusted => {
                return Ok(ToolResult::failure(
                    id,
                    "Not saved: this turn started from incoming text, not from the user, so it \
                     never saves files on the Mac.",
                ));
            }
        };

        if self.approved.as_deref() != Some(id) {
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload {
                    approval: call.card(),
                }),
            ));
        }

        let data = match self.bytes(&call.source).await {
            Ok(data) => data,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let request = Request::SaveFile {
            path: call.path.to_owned(),
            data: FileBytes(data),
            overwrite: call.overwrite,
        };

        Ok(
            match keep_alive(
                &ctx,
                "Saving the file on the Mac",
                ask_once(desktop, &request, MAC_WAIT),
            )
            .await
            {
                Ok(Reply::Saved(SavedFile { path, size })) => ToolResult::success(
                    id,
                    format!(
                        "The user allowed it: saved {} on the Mac ({size} bytes).",
                        path.display()
                    ),
                ),
                Ok(Reply::Failed { reason, .. }) => {
                    ToolResult::failure(id, format!("Not saved: {reason}"))
                }
                Ok(other) => ToolResult::failure(
                    id,
                    format!("The Mac gave an unexpected answer: {other:?}."),
                ),
                Err(MacError::Stopped) => ToolResult::failure(
                    id,
                    "The user stopped Thingy on their Mac, so the file was not saved.",
                ),
                Err(MacError::Lost(why)) => ToolResult::failure(
                    id,
                    format!(
                        "The Mac did not save the file ({why}). Thingy on the Mac may need an \
                         update to save files. Tell the user in one line, and do not send the \
                         file through a command instead."
                    ),
                ),
            },
        )
    }
}

impl SaveFileTool {
    /// The bytes `source` names, at most `MAX_SAVE_FILE`.
    async fn bytes(&self, source: &Source<'_>) -> Result<Vec<u8>, String> {
        let data = match source {
            Source::Kept(file_id) => {
                kept(&self.user, self.session_id, file_id, MAX_SAVE_FILE)
                    .await?
                    .data
            }
            Source::Here(here) => {
                load(*here)
                    .await
                    .map_err(|e| format!("Could not get the file: {e:#}"))?
                    .data
            }
            Source::Mac(_) => return Err("The file is already on the Mac.".to_owned()),
        };

        if data.len() as u64 > MAX_SAVE_FILE {
            return Err(format!(
                "The file is larger than {} MiB.",
                MAX_SAVE_FILE >> 20
            ));
        }

        Ok(data)
    }
}

/// The bytes of `file_id`, kept with chat `chat`, if at most `max`.
async fn kept(user: &User, chat: Uuid, file_id: &str, max: u64) -> Result<Loaded, String> {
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

    let part = user
        .file_part(file_id, 0, file.size)
        .await
        .map_err(unread)?
        .ok_or_else(gone)?;

    if part.data.len() as u64 != file.size {
        return Err(format!("Could not read all of {file_id}."));
    }

    Ok(Loaded {
        name: file.name,
        mime: Some(file.mime),
        data: part.data,
    })
}

pub(crate) const SERVER_NAME: &str = "server_save_file";

/// Where `server_save_file` puts a file given no folder, inside the workspace.
const SERVER_FOLDER: &str = "files";

/// Saves a file from the user's Mac, the chat, the web or base64 on the
/// server's disk, so `server_run_command` can work on it. It writes only to
/// the server's own disk, so it runs without asking, like commands there.
pub(crate) struct ServerSaveFileTool {
    pub(crate) user: Arc<User>,
    pub(crate) session_id: Uuid,
    /// The user's Mac, when its app is connected and the turn may read it.
    pub(crate) desktop: Option<Connection>,
    /// Where a relative `path` goes: `server_shell::WORKSPACE`.
    pub(crate) workspace: PathBuf,
}

/// Where `server_save_file` gets the file, by which argument was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pull<'a> {
    Mac(&'a Path),
    Kept(&'a str),
    Here(Here<'a>),
}

/// The arguments that each name a `server_save_file` source.
const PULL_SOURCES: &[&str] = &["mac_path", "file_id", "url", "data_base64"];

/// The one source the arguments name, or why they do not.
pub(super) fn pull(args: &Value) -> Result<Pull<'_>, &'static str> {
    let given: Vec<(&str, &str)> = PULL_SOURCES
        .iter()
        .filter_map(|&key| text(args, key).map(|value| (key, value)))
        .collect();
    let [(key, value)] = given[..] else {
        return Err("Give exactly one source: `mac_path`, `file_id`, `url` or `data_base64`.");
    };

    Ok(match key {
        "mac_path" => Pull::Mac(Path::new(value)),
        "file_id" => Pull::Kept(value),
        "url" => Pull::Here(Here::Url(value)),
        _ => Pull::Here(Here::Base64 {
            data: value,
            mime: None,
        }),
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
        && !target
            .components()
            .any(|part| part == std::path::Component::ParentDir);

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

#[async_trait]
impl Tool for ServerSaveFileTool {
    fn name(&self) -> &str {
        SERVER_NAME
    }

    fn description(&self) -> &str {
        "Save a file on Thingy's own server, so server_run_command can work on it, such as \
         removing a PDF's password with qpdf. Give exactly one source: `mac_path`, a file on \
         the user's Mac such as ~/Downloads/a.pdf (up to 15 MiB); `file_id`, the id a tool \
         result in this chat gave for a file it kept, such as an email attachment; `url`, an \
         http or https file; or `data_base64`, the bytes as base64. `path` is where in \
         /data/workspace, the only place it saves: relative to it, ending in / for a folder. \
         Default /data/workspace/files/ with the file's own name. An existing file is kept \
         unless `overwrite`. Returns the server path: send a file back to the Mac with \
         mac_save_file and `server_path`, or to the user with attach_file and `path`."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "mac_path": { "type": "string", "description": "Path of a file on the user's Mac; ~ is their home folder" },
                "file_id": { "type": "string", "description": "Id of a file a tool result in this chat kept" },
                "url": { "type": "string", "description": "http or https URL of the file" },
                "data_base64": { "type": "string", "description": "The file's bytes as base64, or a data: URL" },
                "path": { "type": "string", "description": "Where to save it inside /data/workspace, such as hsbc/ or hsbc/a.pdf. Default files/<its name>" },
                "overwrite": { "type": "boolean", "description": "Replace a file already there. Default false." }
            },
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(300)
    }

    fn humanize(&self, args: &Value) -> String {
        match text(args, "mac_path") {
            Some(path) => format!("Copying {path} from the Mac to the server"),
            None => "Saving a file on the server".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let source = match pull(&ctx.args) {
            Ok(source) => source,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let overwrite = ctx.args.get("overwrite").and_then(Value::as_bool) == Some(true);

        let loaded = match source {
            Pull::Mac(path) => read_on_mac(self.desktop.as_ref(), &ctx, path).await,
            Pull::Kept(file_id) => kept(&self.user, self.session_id, file_id, MAX_FILE).await,
            Pull::Here(here) => load(here)
                .await
                .map_err(|e| format!("Could not get the file: {e:#}")),
        };
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let target = match server_target(&self.workspace, text(&ctx.args, "path"), &loaded.name) {
            Ok(target) => target,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        if let Err(reason) = write_new(&target, &loaded.data, overwrite).await {
            return Ok(ToolResult::failure(id, reason));
        }

        Ok(ToolResult::success(
            id,
            format!(
                "Saved {} on the server ({} bytes).",
                target.display(),
                loaded.data.len()
            ),
        ))
    }
}

#[cfg(test)]
#[path = "../tests/tools_save_file.rs"]
mod tests;
