//! Admin commands over a local Unix socket (`thingy-admin`): one command line in, reply lines out.
//!
//! `rescan [USER_ID]` rereads mailboxes and calendars into memories; `split-memories USER_ID`
//! reviews one user's memories in batches; `tidy-memories USER_ID` merges duplicates and
//! drops stale facts across all of one user's memories, then picks their profile again;
//! `merge-logs USER_ID [apply]` counts, or with `apply` merges, the logs of finished tasks into
//! one summary each.
//! `reembed-memories [USER_ID]` moves memories to the embedding model each user wants,
//! or embeds them again in the model they are in.
//! `eval-models JSON` runs one prompt on several models in a chat without acting and
//! replies with the Markdown report (see `run::eval`); `JSON` is an [`EvalModels`].

use super::{App, run::History};
use crate::{account::user::Merge, memory::memories::LOG_IDLE, memory::profile};

const USAGE: &str = "usage: rescan [USER_ID] | split-memories USER_ID | tidy-memories USER_ID | merge-logs USER_ID [apply] | reembed-memories [USER_ID] | eval-models JSON";
/// The admin command that runs an [`EvalModels`].
pub const EVAL_MODELS: &str = "eval-models";
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

/// Listens on `path`, readable and writable by the server's user only.
pub fn serve(app: Arc<App>, path: PathBuf) -> Result<()> {
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(error).with_context(|| format!("removing {}", path.display()));
        }
        _ => {}
    }

    let listener =
        UnixListener::bind(&path).with_context(|| format!("binding {}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    log::info!("admin socket at {}", path.display());
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let app = app.clone();
                    tokio::spawn(async move {
                        if let Err(error) = answer(&app, stream).await {
                            log::warn!("admin: {error:#}");
                        }
                    });
                }
                Err(error) => log::warn!("admin: accept failed: {error}"),
            }
        }
    });
    Ok(())
}

/// The socket next to the config file.
pub fn default_path(config: &Path) -> PathBuf {
    config.with_file_name("admin.sock")
}

async fn answer(app: &Arc<App>, stream: UnixStream) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    BufReader::new(read).read_line(&mut line).await?;
    let words: Vec<&str> = line.split_whitespace().collect();
    let reply = match words.as_slice() {
        [EVAL_MODELS, ..] => eval_models(app, line.trim_start()[EVAL_MODELS.len()..].trim()).await,
        ["rescan"] => rescan(app, None).await,
        ["rescan", user] => rescan(app, Some(user)).await,
        ["split-memories", user] => split_memories(app, user).await,
        ["tidy-memories", user] => tidy_memories(app, user).await,
        ["merge-logs", user] => merge_logs(app, user, false).await,
        ["merge-logs", user, "apply"] => merge_logs(app, user, true).await,
        ["reembed-memories"] => reembed_memories(app, None).await,
        ["reembed-memories", user] => reembed_memories(app, Some(user)).await,
        _ => Ok(vec![USAGE.to_owned()]),
    };
    let lines = reply.unwrap_or_else(|error| vec![format!("error: {error:#}")]);

    for line in lines {
        write.write_all(line.as_bytes()).await?;
        write.write_all(b"\n").await?;
    }

    Ok(())
}

/// What `thingy-admin eval-models` asks for: one prompt in a user's chat, on each model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalModels {
    pub user: String,
    pub chat: String,
    pub prompt: String,
    /// Models as the config names them, such as `openrouter:vendor/model`.
    pub models: Vec<String>,
    /// Start with no history.
    #[serde(default)]
    pub fresh: bool,
    /// Start from the history before the first user message holding this text.
    #[serde(default)]
    pub before_message: Option<String>,
    /// Most tool calls in one model's run.
    pub max_calls: usize,
}

impl EvalModels {
    pub(crate) fn history(&self) -> History {
        match (&self.before_message, self.fresh) {
            (_, true) => History::Fresh,
            (Some(text), false) => History::Before(text.clone()),
            (None, false) => History::Chat,
        }
    }
}

async fn eval_models(app: &Arc<App>, json: &str) -> Result<Vec<String>> {
    let request: EvalModels = serde_json::from_str(json).context("reading the eval request")?;
    let report = app.eval_models(&request).await?;
    Ok(report.lines().map(str::to_owned).collect())
}

async fn split_memories(app: &Arc<App>, id: &str) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let changed = user
        .split_existing_memories(app.background_generator(user.id()))
        .await?;
    Ok(vec![format!("split memories: {changed} changes")])
}

async fn tidy_memories(app: &Arc<App>, id: &str) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let changed = user
        .tidy_memories(app.background_generator(user.id()))
        .await?;
    Ok(vec![format!("tidied memories: {changed} changes")])
}

/// Merges the logs of a user's finished tasks into summaries; a dry run only counts them.
/// Prints counts only, never memory text.
async fn merge_logs(app: &Arc<App>, id: &str, apply: bool) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let merge = match apply {
        true => Merge::Apply(app.background_generator(user.id())),
        false => Merge::DryRun,
    };
    let merged = user.merge_logs(merge, LOG_IDLE, None).await?;
    let mode = if apply { "merged" } else { "dry run" };
    Ok(vec![format!(
        "{mode}: {} log clusters, {} logs, {} summaries written",
        merged.clusters, merged.logs, merged.summaries
    )])
}

/// Starts re-embedding the memories of `only`, or of every user; the mover does the work.
async fn reembed_memories(app: &Arc<App>, only: Option<&str>) -> Result<Vec<String>> {
    let users: Vec<_> = app
        .users()
        .into_iter()
        .filter(|user| only.is_none_or(|id| user.id() == id))
        .collect();
    if users.is_empty() {
        return Ok(vec!["no such user".to_owned()]);
    }

    let mut lines = Vec::new();

    for user in &users {
        user.reembed_memories().await?;
        let settings = user.embedding_settings().await?;
        let line = match settings.moving {
            Some(moving) => format!(
                "{}: {} memories to {}, {} done",
                user.id(),
                moving.total,
                moving.to,
                moving.done
            ),
            None => format!("{}: no memories", user.id()),
        };
        lines.push(line);
    }

    Ok(lines)
}

async fn rescan(app: &Arc<App>, only: Option<&str>) -> Result<Vec<String>> {
    let users: Vec<_> = app
        .users()
        .into_iter()
        .filter(|user| only.is_none_or(|id| user.id() == id))
        .collect();
    if users.is_empty() {
        return Ok(vec!["no such user".to_owned()]);
    }

    let mut lines = Vec::new();
    let mut rescanned = 0;

    for user in &users {
        let connected: Vec<String> = match user.apps().await {
            Ok(apps) => apps
                .into_iter()
                .filter(|app| app.connected)
                .map(|app| app.slug)
                .collect(),
            Err(error) => {
                lines.push(format!("{}: apps not listed: {error:?}", user.id()));
                continue;
            }
        };
        let started = match profile::reread(app, user, &connected).await {
            Ok(started) => started,
            Err(error) => {
                lines.push(format!("{}: rescan not started: {error:?}", user.id()));
                continue;
            }
        };

        if started.is_empty() {
            continue;
        }

        let names: Vec<&str> = started.iter().map(|source| source.key()).collect();
        lines.push(format!("{}: {}", user.id(), names.join(", ")));
        rescanned += 1;
    }

    log::info!("admin: rescan started; users={rescanned}");
    lines.push(format!("rescan started for {rescanned} users"));
    Ok(lines)
}
