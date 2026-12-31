//! Admin commands over a local Unix socket (`thingy-server admin`): one command line in, reply lines out.
//!
//! `rescan [USER_ID]` rereads mailboxes and calendars into memories; `compact-memories USER_ID`
//! consolidates related memories, prunes clutter, and links relations in one reversible run;
//! `undo-memories USER_ID [RUN_ID]` reverses a consolidation run; `tidy-memories USER_ID` runs
//! full consolidation across all of one user's memories;
//! `merge-logs USER_ID [apply]` counts, or with `apply` merges, the logs of finished tasks into
//! one summary each.
//! `sort-memories USER_ID [apply]` says, or with `apply` changes, what kind of memory each older
//! one is and when it happened.
//! `reembed-memories [USER_ID]` moves memories to the embedding model each user wants,
//! or embeds them again in the model they are in.
//! `eval-models JSON` runs one prompt on several models in a chat without acting; `JSON` is
//! an [`EvalModels`]. It replies with one [`EvalEvent`] per line as the runs go, as JSON,
//! ending with the Markdown report (see `run::eval`).

use super::{App, run::History};
use crate::{
    account::user::{Merge, compaction_change_count},
    memory::memories::LOG_IDLE,
    memory::profile,
};
use uuid::Uuid;

const USAGE: &str = "usage: rescan [USER_ID] | compact-memories USER_ID | undo-memories USER_ID [RUN_ID] | tidy-memories USER_ID | merge-logs USER_ID [apply] | sort-memories USER_ID [apply] | reembed-memories [USER_ID] | eval-models JSON";
/// The admin command that runs an [`EvalModels`].
pub const EVAL_MODELS: &str = "eval-models";
use anyhow::{Context, Result};
use flashmind::types::ReasoningLevel;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream, unix::OwnedWriteHalf},
    sync::mpsc,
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

    if let [EVAL_MODELS, ..] = words.as_slice() {
        return eval_models(app, line.trim_start()[EVAL_MODELS.len()..].trim(), write).await;
    }

    let reply = match words.as_slice() {
        ["rescan"] => rescan(app, None).await,
        ["rescan", user] => rescan(app, Some(user)).await,
        ["compact-memories", user] => compact_memories(app, user).await,
        ["undo-memories", user] => undo_memories(app, user, None).await,
        ["undo-memories", user, run] => undo_memories(app, user, Some(run)).await,
        ["tidy-memories", user] => tidy_memories(app, user).await,
        ["merge-logs", user] => merge_logs(app, user, false).await,
        ["merge-logs", user, "apply"] => merge_logs(app, user, true).await,
        ["sort-memories", user] => sort_memories(app, user, false).await,
        ["sort-memories", user, "apply"] => sort_memories(app, user, true).await,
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

/// What `thingy-server admin eval-models` asks for: one prompt in a user's chat, on each model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalModels {
    pub user: String,
    pub chat: String,
    pub prompt: String,
    /// Models as the config names them, such as `openrouter:vendor/model`.
    pub models: Vec<String>,
    /// Thinking level; uses the server's configured default when omitted.
    #[serde(default)]
    pub thinking: Option<ReasoningLevel>,
    /// Start with no history.
    #[serde(default)]
    pub fresh: bool,
    /// Start from the history before the first user message holding this text.
    #[serde(default)]
    pub before_message: Option<String>,
    /// Most tool calls in one model's run; `None` for no limit.
    #[serde(default)]
    pub max_calls: Option<usize>,
    /// Run one model at a time instead of all at once.
    #[serde(default)]
    pub sequential: bool,
}

/// What an eval run sends back as it goes, one JSON line each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EvalEvent {
    /// The runs are about to start.
    Started {
        prompt: String,
        chat: String,
        /// Where the history starts, in words.
        history: String,
        #[serde(default)]
        thinking: Option<ReasoningLevel>,
        models: Vec<String>,
    },
    Thinking {
        model: String,
        delta: String,
    },
    Reply {
        model: String,
        delta: String,
    },
    Call {
        model: String,
        id: String,
        name: String,
        args: Value,
    },
    /// How a call ended; a call that was not done carries what it would have sent.
    Result {
        model: String,
        id: String,
        outcome: CallOutcome,
        args: Value,
    },
    Done {
        model: String,
        totals: RunTotals,
    },
    /// Every run is done: the Markdown report.
    Report {
        markdown: String,
    },
    Error {
        message: String,
    },
}

/// How a model's run ended and what it used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunTotals {
    /// How the run ended, such as `replied` or `timed out`.
    pub end: String,
    pub error: Option<String>,
    pub requests: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cached: u64,
    /// USD, when the provider said.
    pub cost: Option<Decimal>,
    pub seconds: f64,
}

/// How a tool call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallOutcome {
    Ran,
    Failed,
    /// It acts, so it was not done.
    Blocked,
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

/// Runs the eval and writes its events as JSON lines while it goes, the report last.
async fn eval_models(app: &Arc<App>, json: &str, mut write: OwnedWriteHalf) -> Result<()> {
    let (events, mut received) = mpsc::unbounded_channel();
    let run = {
        let app = app.clone();
        let json = json.to_owned();
        tokio::spawn(async move {
            let request: EvalModels =
                serde_json::from_str(&json).context("reading the eval request")?;
            app.eval_models(&request, &events).await
        })
    };

    while let Some(event) = received.recv().await {
        write_event(&mut write, &event).await?;
    }

    let last = match run.await {
        Ok(Ok(markdown)) => EvalEvent::Report { markdown },
        Ok(Err(error)) => EvalEvent::Error {
            message: format!("{error:#}"),
        },
        Err(error) => EvalEvent::Error {
            message: format!("the eval stopped: {error}"),
        },
    };
    write_event(&mut write, &last).await
}

async fn write_event(write: &mut OwnedWriteHalf, event: &EvalEvent) -> Result<()> {
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    write.write_all(&line).await?;
    Ok(())
}

async fn compact_memories(app: &Arc<App>, id: &str) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let report = user.compact_all_memories(app).await?;
    Ok(vec![format!(
        "compacted memories (run {}): {} folded, {} pruned, {} relations, {} topics, {} unchanged",
        report.id,
        report.folded,
        report.pruned,
        report.relations,
        report.observations,
        report.skipped
    )])
}

async fn undo_memories(app: &Arc<App>, id: &str, run: Option<&str>) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let run_id = match run {
        Some(raw) => raw.parse::<Uuid>().context("invalid run uuid")?,
        None => {
            let runs = user.memory_improvements().await?;
            let Some(found) = runs.into_iter().find(|r| r.can_undo && !r.undone) else {
                return Ok(vec!["no undoable memory run".to_owned()]);
            };
            found.id
        }
    };
    let report = user
        .undo_improvement(run_id)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(vec![format!("undid memory run {}", report.id)])
}

async fn tidy_memories(app: &Arc<App>, id: &str) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let report = user.compact_all_memories(app).await?;
    let changed = compaction_change_count(&report);
    Ok(vec![format!("tidied memories: {changed} changes")])
}

/// Merges the logs of a user's finished tasks into summaries; a dry run only counts them.
/// Prints counts only, never memory text.
async fn merge_logs(app: &Arc<App>, id: &str, apply: bool) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let llm = app.background_llm(user.id());
    let merge = match apply {
        true => Merge::Apply(app.generator_at(user.id(), &llm)),
        false => Merge::DryRun,
    };
    let merged = user.merge_logs(merge, LOG_IDLE, None).await?;
    let mode = if apply { "merged" } else { "dry run" };
    Ok(vec![format!(
        "{mode}: {} log clusters, {} logs, {} summaries written",
        merged.clusters, merged.logs, merged.summaries
    )])
}

/// Gives a user's older memories their kind and day; a dry run only lists the changes.
/// Prints ids, kinds and dates, never memory text.
async fn sort_memories(app: &Arc<App>, id: &str, apply: bool) -> Result<Vec<String>> {
    let Some(user) = app.users().into_iter().find(|user| user.id() == id) else {
        return Ok(vec!["no such user".to_owned()]);
    };
    let sorted = app.sort_memories(&user, apply).await?;
    let mut lines: Vec<String> = sorted.changes.iter().map(ToString::to_string).collect();
    let mode = if apply { "sorted" } else { "dry run" };
    lines.push(format!(
        "{mode}: {} read, {} changed, {} events taken out of summaries, {} not sorted",
        sorted.read,
        sorted.changes.len(),
        sorted.freed,
        sorted.failed
    ));
    Ok(lines)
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
        if !user
            .memory_capabilities()
            .await
            .is_ok_and(|cap| cap.embedding_models)
        {
            lines.push(format!("{}: skipped (external memory backend)", user.id()));
            continue;
        }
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
        let mut connected: Vec<String> = match user.apps().await {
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
        if let Ok(servers) = user.list_custom_mcp().await {
            connected.extend(
                servers
                    .into_iter()
                    .filter(|server| server.connected)
                    .map(|server| server.id),
            );
        }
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
