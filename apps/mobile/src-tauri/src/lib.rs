mod actions;
mod dashboard;
#[path = "../../../desktop/core/src/chat/email.rs"]
mod email;
mod files;
mod providers;
mod steps;
use anyhow::Context;
use base64::{Engine, engine::general_purpose::STANDARD};
use iroh::{EndpointId, SecretKey};
use std::time::Duration;
use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::ipc::Channel;
use tauri::{Manager, State};
use thingy_proto::{
    ApiError, AppIntegration, ArchiveSession, Bot, Call, Chat, CreateBot, CreateCron, Cron,
    DeleteBot, DeleteSession, GetEvents, GetSession, HistoryEntry, InviteDevice, ListApps,
    ListBots, ListChats, ListCrons, ListMcpServers, ListMemories, ListSkills, ListWebhooks,
    McpServer, Memory, OpenCronChat, PinSession, Platform, PromptSuggestions, ReadSession,
    RenameSession, RunEvent, Session, Skill, SuggestPrompts, SyncSession, TurnRevision,
    UnreadSession, UpdateBot, UpdateCron, UpdateMemory, UpdateSkill, UpdateWebhook, WebhooksState,
    client::{Client, refusal},
    http::Refusal,
    link::{SignIn, pairing_uri, read_sign_in},
};
use thingy_proto::{AppEvent, PendingApproval, follow::Follow};
use thingy_proto::{
    Approval, ChoiceAsk, DeviceQuery, HistoryTool, ListOwnerModelChoices, MAX_UPLOAD,
    OwnerModelChoices, ReasoningLevel, SecretAsk, Upload, WebSource,
};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

/// How often in a row a reply's connection may drop before it is given up.
const MAX_DROPS: u32 = 6;

const PLATFORM: Platform = if cfg!(target_os = "ios") {
    Platform::Ios {}
} else {
    Platform::Android {}
};

const READ_TIMEOUT: Duration = Duration::from_secs(12);

fn retryable(error: &anyhow::Error) -> bool {
    !error.is::<ApiError>() && refusal(error).is_none()
}

struct Phone {
    key: SecretKey,
    client: Mutex<Option<Arc<Client>>>,
    /// The server refused this device's key: it was removed from the account.
    removed: AtomicBool,
}

impl Phone {
    fn connect(&self, id: EndpointId) -> anyhow::Result<Arc<Client>> {
        Ok(Arc::new(
            Client::new(&format!("iroh:{id}"), self.key.clone())?
                .with_app(PLATFORM, env!("CARGO_PKG_VERSION")),
        ))
    }
    fn current(&self) -> anyhow::Result<Arc<Client>> {
        self.client
            .lock()
            .map_err(|_| anyhow::anyhow!("Connection unavailable"))?
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Connect your phone first"))
    }
    // A suspended phone can keep a stale relay connection after changing networks.
    // Replace it once even when several reads fail together.
    fn reconnect(&self, old: &Arc<Client>) -> anyhow::Result<Arc<Client>> {
        let fresh = Arc::new(
            Client::new(old.base(), self.key.clone())?
                .with_app(PLATFORM, env!("CARGO_PKG_VERSION")),
        );
        let mut slot = self
            .client
            .lock()
            .map_err(|_| anyhow::anyhow!("Connection unavailable"))?;
        let current = slot.as_mut().context("Connect your phone first")?;

        if Arc::ptr_eq(current, old) {
            *current = fresh;
        }

        Ok(current.clone())
    }

    async fn read<R: Call + Sync>(&self, request: &R) -> anyhow::Result<R::Reply> {
        self.note(self.read_once(request).await)
    }

    /// Remembers that a reply said this device was removed, for `removed`.
    fn note<T>(&self, reply: anyhow::Result<T>) -> anyhow::Result<T> {
        if let Err(error) = &reply
            && refusal(error) == Some(Refusal::Revoked)
        {
            self.removed.store(true, Ordering::SeqCst);
        }

        reply
    }

    async fn read_once<R: Call + Sync>(&self, request: &R) -> anyhow::Result<R::Reply> {
        let client = self.current()?;
        match timeout(READ_TIMEOUT, client.call(request)).await {
            Ok(Ok(reply)) => return Ok(reply),
            Ok(Err(error)) if !retryable(&error) => return Err(error),
            _ => {}
        }
        let fresh = self.reconnect(&client)?;
        timeout(READ_TIMEOUT, fresh.call(request))
            .await
            .context("The assistant is unreachable. Check your connection and retry.")?
    }

    fn load(dir: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("identity");
        let key = if path.try_exists()? {
            let bytes: [u8; 32] = fs::read(path)?
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid device key"))?;
            SecretKey::from_bytes(&bytes)
        } else {
            use std::io::Write;
            let key = SecretKey::generate();
            let mut options = fs::OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .create_new(true)
                .write(true)
                .open(path)?
                .write_all(&key.to_bytes())?;
            key
        };
        let mut phone = Self {
            key,
            client: Mutex::new(None),
            removed: AtomicBool::new(false),
        };
        let address = dir.join("assistant");
        if address.try_exists()? {
            phone.client = Mutex::new(Some(phone.connect(fs::read_to_string(address)?.parse()?)?));
        }
        Ok(phone)
    }
}

#[tauri::command]
fn scan_assistant(value: String) -> Result<SignIn, &'static str> {
    read_sign_in(&value)
}

#[tauri::command]
async fn invite(phone: State<'_, Phone>) -> tauri::Result<(String, String, u64)> {
    let client = phone.current()?;
    let server = client.server_id().await?;
    let invite = client
        .call(&InviteDevice {
            name: "Phone".into(),
        })
        .await?;
    let remaining = invite
        .expires_at
        .duration_since(std::time::SystemTime::now())
        .unwrap_or_default();
    Ok((
        pairing_uri(server, &invite.code),
        invite.code,
        remaining.as_secs(),
    ))
}

#[tauri::command]
async fn connect(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    address: String,
    code: String,
) -> tauri::Result<()> {
    let id = address
        .trim()
        .trim_start_matches("iroh:")
        .parse::<EndpointId>()
        .map_err(anyhow::Error::from)?;
    let client = phone.connect(id)?;
    if !code.trim().is_empty() {
        client.join_as_guest(&code).await?;
    } else {
        client.call(&ListChats {}).await?;
    }
    fs::write(app.path().app_data_dir()?.join("assistant"), id.to_string())?;
    *phone
        .client
        .lock()
        .map_err(|_| anyhow::anyhow!("Connection unavailable"))? = Some(phone.connect(id)?);
    phone.removed.store(false, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
fn is_linked(phone: State<'_, Phone>) -> tauri::Result<bool> {
    let client = phone
        .client
        .lock()
        .map_err(|_| anyhow::anyhow!("Connection unavailable"))?;
    Ok(client.is_some())
}

#[tauri::command]
fn removed(phone: State<'_, Phone>) -> bool {
    phone.removed.load(Ordering::SeqCst)
}

#[tauri::command]
async fn chats(phone: State<'_, Phone>) -> tauri::Result<Option<Vec<Session>>> {
    Ok(Some(phone.read(&ListChats {}).await?))
}

type MessageRow = (bool, String, Option<i64>, Vec<HistoryTool>);

#[derive(Default, serde::Serialize)]
struct History {
    messages: Vec<MessageRow>,
    scheduled: Vec<i64>,
    pending: Option<Waiting>,
}

#[derive(serde::Serialize)]
struct Waiting {
    query_id: String,
    approval: Approval,
}

#[derive(serde::Serialize)]
struct ApprovalNotice {
    session_id: String,
    pending: PendingApproval,
    resolved: bool,
}

#[tauri::command]
async fn watch_approvals(
    phone: State<'_, Phone>,
    watcher: State<'_, Mutex<Option<Follow>>>,
    notices: Channel<Option<ApprovalNotice>>,
    updates: Channel<i64>,
) -> tauri::Result<()> {
    let client = phone.current()?;
    let follow = Follow::start(
        client,
        Arc::new(move |event| {
            if let AppEvent::Updated { last } = event {
                let _ = updates.send(last);
            } else if let AppEvent::Notice { notice, .. } = event
                && !notice.group
            {
                let notice = *notice;
                let _ = notices.send(notice.approval.map(|pending| ApprovalNotice {
                    session_id: notice.session_id,
                    pending,
                    resolved: notice.changed,
                }));
            }
            // Receiving a card does not mean the user saw it. Keep push delivery.
            false
        }),
    );
    *watcher
        .lock()
        .map_err(|_| anyhow::anyhow!("Approval updates unavailable"))? = Some(follow);
    Ok(())
}

#[derive(serde::Serialize)]
struct PageTurn {
    revision: TurnRevision,
    history: Option<History>,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum HistoryReply {
    Page { turns: Vec<PageTurn>, more: bool },
    Legacy(History),
}

#[tauri::command]
fn history_scope(phone: State<'_, Phone>) -> tauri::Result<String> {
    // The version drops the copies kept before sent files had their cards.
    Ok(format!(
        "{}:{}:3",
        phone.key.public(),
        phone.current()?.base()
    ))
}

#[tauri::command]
async fn history(
    phone: State<'_, Phone>,
    id: Uuid,
    before: Option<i64>,
    known: Vec<TurnRevision>,
    turns: u32,
) -> tauri::Result<HistoryReply> {
    let request = SyncSession {
        id,
        before,
        known,
        turns: Some(turns),
    };

    match phone.read(&request).await {
        Ok(page) => {
            // A server from before `turns` sends more; only the newest are kept.
            let extra = page
                .turns
                .len()
                .saturating_sub(usize::try_from(turns).unwrap_or(usize::MAX));
            return Ok(HistoryReply::Page {
                turns: page
                    .turns
                    .into_iter()
                    .skip(extra)
                    .map(|turn| PageTurn {
                        revision: turn.revision,
                        history: turn.entries.map(chat_history),
                    })
                    .collect(),
                more: page.more || extra > 0,
            });
        }
        Err(e) => match e.downcast_ref::<ApiError>() {
            Some(ApiError::NotFound {}) => {
                return Ok(HistoryReply::Page {
                    turns: Vec::new(),
                    more: false,
                });
            }
            Some(ApiError::BadRequest { message }) if message == "SyncSession is not a request" => {
            }
            _ => return Err(e.into()),
        },
    }

    let entries = match phone.read(&GetSession { id: id.to_string() }).await {
        Ok(entries) => entries,
        Err(e) if matches!(e.downcast_ref::<ApiError>(), Some(ApiError::NotFound {})) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(HistoryReply::Legacy(chat_history(entries)))
}

fn chat_history(entries: Vec<HistoryEntry>) -> History {
    let mut pending = None;
    let mut scheduled = Vec::new();
    let messages = entries
        .into_iter()
        .filter_map(|entry| match entry {
            HistoryEntry::User {
                content, timestamp, ..
            } => Some((true, content, Some(timestamp), vec![])),
            HistoryEntry::Assistant {
                content,
                timestamp,
                tools,
                ..
            } => {
                let tools = tools.into_iter().map(steps::shown).collect();
                Some((false, content, Some(timestamp), tools))
            }
            HistoryEntry::Scheduled { label, timestamp } => {
                scheduled.push(timestamp);
                Some((false, label, Some(timestamp), vec![]))
            }
            HistoryEntry::Approval { query_id, approval } => {
                pending = Some(Waiting { query_id, approval });
                None
            }
        })
        .collect();
    History {
        messages,
        pending,
        scheduled,
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
enum ReplyUpdate {
    /// The reply waits on something the phone does not show.
    Waiting(String),
    /// More of the thought the model is writing.
    Thinking(String),
    /// The server summarizes the chat's older messages, or is done with it.
    Compacting(bool),
    /// The server is out of reach, or back.
    Unreachable(bool),
    Text(String),
    /// The run failed, and says why. The prompt reached it, so it stays.
    Failed(String),
    Started(String),
    /// A tool call started; its `Step` follows once it ends.
    Tool {
        name: String,
        call_id: String,
        description: String,
    },
    Step(HistoryTool),
    Sources(Vec<WebSource>),
    Approval {
        query_id: String,
        approval: Approval,
    },
    Choice {
        run_id: String,
        query_id: String,
        ask: ChoiceAsk,
    },
    Secret {
        run_id: String,
        query_id: String,
        ask: SecretAsk,
    },
}

#[derive(serde::Deserialize)]
struct TurnOptions {
    request_id: Uuid,
    model: Option<String>,
    thinking: Option<ReasoningLevel>,
    images: Vec<String>,
    files: Vec<Attachment>,
    resume: Option<String>,
}

#[derive(serde::Deserialize)]
struct Attachment {
    name: String,
    mime: String,
    data: String,
}

fn uploads(files: Vec<Attachment>) -> anyhow::Result<Vec<Upload>> {
    let mut left = MAX_UPLOAD;
    files
        .into_iter()
        .map(|file| {
            let data = STANDARD.decode(file.data)?;
            left = left.checked_sub(data.len()).context("Files exceed 5 MB")?;
            Ok(Upload {
                name: file.name,
                mime: file.mime,
                data,
            })
        })
        .collect()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum TurnResult {
    Completed,
    Reconnected,
    Waiting,
    Cancelled,
    Failed,
}

#[tauri::command]
async fn send(
    phone: State<'_, Phone>,
    id: Uuid,
    message: String,
    bot_id: Option<String>,
    options: TurnOptions,
    delta: Channel<ReplyUpdate>,
) -> tauri::Result<TurnResult> {
    if options.images.len() > 8 {
        return Err(anyhow::anyhow!("Attach up to eight images").into());
    }
    let request = Chat {
        bot_id,
        session_id: id,
        request_id: options.request_id,
        message,
        images: options.images,
        model: None,
        model_pick: options.model,
        thinking: None,
        platform: Some(PLATFORM),
        files: uploads(options.files)?,
        research: false,
        voice: None,
        spoken: false,
        screen: None,
        progress: true,
        thinking_pick: options.thinking,
        secrets: true,
        choices: true,
        agents: false,
    };
    let mut client = phone.current()?;
    // The server deduplicates chat submissions by request_id. Never mint a new
    // request when the connection drops before we receive the response headers.
    let mut run = options.resume;
    let mut replies = if let Some(run_id) = run.clone() {
        timeout(
            READ_TIMEOUT,
            client.stream(&GetEvents {
                run_id,
                after: 0,
                progress: true,
                secrets: true,
                choices: true,
                agents: false,
            }),
        )
        .await
        .context("Could not resume reply")??
    } else {
        match timeout(READ_TIMEOUT, client.stream(&request)).await {
            Ok(Ok(stream)) => stream,
            Ok(Err(error)) if !retryable(&error) => return Err(error.into()),
            _ => {
                delta.send(ReplyUpdate::Unreachable(true))?;
                client = phone.reconnect(&client)?;
                timeout(READ_TIMEOUT, client.stream(&request))
                    .await
                    .context("Could not confirm delivery. Check the chat before sending again.")??
            }
        }
    };
    let mut after = 0;
    let mut resumed = false;
    let mut drops: u32 = 0;
    loop {
        let event = match timeout(Duration::from_secs(90), replies.next()).await {
            Ok(Ok(Some(event))) => event,
            Ok(Err(error)) if !retryable(&error) => return Err(error.into()),
            _ if drops < MAX_DROPS && run.is_some() => {
                drops += 1;
                resumed = true;
                delta.send(ReplyUpdate::Unreachable(true))?;

                // The first try is at once; the ones after it wait longer each time.
                if drops > 1 {
                    sleep(Duration::from_secs(1 << (drops - 1))).await;
                }

                client = phone.reconnect(&client)?;
                let resume = GetEvents {
                    run_id: run.clone().context("Missing run")?,
                    after,
                    progress: true,
                    secrets: true,
                    choices: true,
                    agents: false,
                };

                match timeout(READ_TIMEOUT, client.stream(&resume)).await {
                    Ok(Ok(stream)) => {
                        replies = stream;
                        delta.send(ReplyUpdate::Unreachable(false))?;
                    }
                    Ok(Err(error)) if !retryable(&error) => return Err(error.into()),
                    _ => {}
                }

                continue;
            }
            _ => {
                return Err(anyhow::anyhow!(
                    "Reply interrupted. Reopen this chat to check its history."
                )
                .into());
            }
        };
        after = event.seq;
        drops = 0;
        match event.event {
            RunEvent::RunStarted { run_id, .. } => {
                delta.send(ReplyUpdate::Started(run_id.clone()))?;
                run = Some(run_id);
            }
            RunEvent::ReasoningDelta { delta: thought } => {
                delta.send(ReplyUpdate::Thinking(thought))?
            }
            RunEvent::ToolStarted {
                name,
                call_id,
                description,
            } => {
                delta.send(ReplyUpdate::Tool {
                    name,
                    call_id,
                    description,
                })?;
            }
            RunEvent::ToolResult {
                name,
                call_id,
                output,
                success,
            } => {
                delta.send(ReplyUpdate::Step(steps::shown(HistoryTool {
                    name,
                    call_id,
                    output,
                    success,
                })))?;
            }
            RunEvent::Sources { sources } => delta.send(ReplyUpdate::Sources(sources))?,
            RunEvent::DeviceQuery { query_id, query } => {
                let run_id = run.clone().context("No active run")?;
                match query {
                    DeviceQuery::Approve { approval } => {
                        delta.send(ReplyUpdate::Approval { query_id, approval })?
                    }
                    DeviceQuery::Choice { ask } => delta.send(ReplyUpdate::Choice {
                        run_id,
                        query_id,
                        ask,
                    })?,
                    DeviceQuery::Secret { ask } => delta.send(ReplyUpdate::Secret {
                        run_id,
                        query_id,
                        ask,
                    })?,
                    _ => {
                        delta.send(ReplyUpdate::Waiting("Waiting for the desktop".into()))?;
                        continue;
                    }
                }
            }
            // Not asked for.
            RunEvent::AgentStarted { .. } => {}
            RunEvent::Compacting {} => delta.send(ReplyUpdate::Compacting(true))?,
            RunEvent::Compacted {} => delta.send(ReplyUpdate::Compacting(false))?,

            RunEvent::TextDelta { delta: text } => delta.send(ReplyUpdate::Text(text))?,
            RunEvent::Error { message } => {
                delta.send(ReplyUpdate::Failed(message))?;
                return Ok(TurnResult::Failed);
            }
            RunEvent::RunFinished { status, .. } => {
                return Ok(match status.as_str() {
                    "completed" if resumed => TurnResult::Reconnected,
                    "completed" => TurnResult::Completed,
                    "waiting" => TurnResult::Waiting,
                    "cancelled" | "canceled" | "interrupted" => TurnResult::Cancelled,
                    _ => {
                        delta.send(ReplyUpdate::Failed(format!("Reply ended ({status}).")))?;
                        TurnResult::Failed
                    }
                });
            }
            _ => {}
        }
    }
}

#[tauri::command]
fn new_id() -> Uuid {
    Uuid::new_v4()
}

#[tauri::command]
async fn suggestions(phone: State<'_, Phone>) -> tauri::Result<PromptSuggestions> {
    Ok(phone
        .current()?
        .call(&SuggestPrompts { refresh: false })
        .await?)
}

#[tauri::command]
async fn enable_webhook(phone: State<'_, Phone>, id: String, enabled: bool) -> tauri::Result<()> {
    phone
        .current()?
        .call(&UpdateWebhook {
            id,
            enabled: Some(enabled),
            name: None,
            custom_domain: None,
            clear_custom_domain: false,
            secret: None,
            clear_secret: false,
            prompt: None,
            clear_prompt: false,
            bot_id: None,
            clear_bot: false,
        })
        .await?;
    Ok(())
}

#[tauri::command]
async fn bots(phone: State<'_, Phone>) -> tauri::Result<Vec<Bot>> {
    Ok(phone.read(&ListBots {}).await?)
}

#[tauri::command]
async fn models(phone: State<'_, Phone>) -> tauri::Result<OwnerModelChoices> {
    Ok(phone.read(&ListOwnerModelChoices {}).await?)
}

#[tauri::command]
async fn apps(phone: State<'_, Phone>) -> tauri::Result<Vec<AppIntegration>> {
    Ok(phone.read(&ListApps { telegram: true }).await?)
}

#[tauri::command]
async fn mcps(phone: State<'_, Phone>) -> tauri::Result<Vec<McpServer>> {
    Ok(phone.read(&ListMcpServers {}).await?)
}

#[tauri::command]
async fn memories(phone: State<'_, Phone>) -> tauri::Result<Vec<Memory>> {
    Ok(phone.read(&ListMemories {}).await?)
}

#[tauri::command]
async fn routines(phone: State<'_, Phone>) -> tauri::Result<Vec<Cron>> {
    Ok(phone.read(&ListCrons {}).await?)
}

#[tauri::command]
async fn skills(phone: State<'_, Phone>) -> tauri::Result<Vec<Skill>> {
    Ok(phone.read(&ListSkills {}).await?)
}

#[tauri::command]
async fn webhooks(phone: State<'_, Phone>) -> tauri::Result<WebhooksState> {
    Ok(phone.read(&ListWebhooks {}).await?)
}

#[tauri::command]
async fn create_bot(phone: State<'_, Phone>, request: CreateBot) -> tauri::Result<Bot> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn update_bot(phone: State<'_, Phone>, request: UpdateBot) -> tauri::Result<Bot> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn delete_bot(phone: State<'_, Phone>, request: DeleteBot) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn pin_chat(phone: State<'_, Phone>, request: PinSession) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn archive_chat(phone: State<'_, Phone>, request: ArchiveSession) -> tauri::Result<()> {
    match phone.current()?.call(&request).await {
        Err(e)
            if matches!(e.downcast_ref::<ApiError>(), Some(ApiError::BadRequest { message })
            if message.starts_with("unknown op") || message.ends_with(" is not a request")) =>
        {
            Err(anyhow::anyhow!("Update your Thingy server to archive chats.").into())
        }
        answer => Ok(answer?),
    }
}

#[tauri::command]
async fn read_chat(phone: State<'_, Phone>, request: ReadSession) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn unread_chat(phone: State<'_, Phone>, request: UnreadSession) -> tauri::Result<()> {
    match phone.current()?.call(&request).await {
        Err(e)
            if matches!(e.downcast_ref::<ApiError>(), Some(ApiError::BadRequest { message })
            if message.starts_with("unknown op") || message.ends_with(" is not a request")) =>
        {
            Err(anyhow::anyhow!("Update your Thingy server to mark chats unread.").into())
        }
        answer => Ok(answer?),
    }
}

#[tauri::command]
async fn delete_chat(phone: State<'_, Phone>, request: DeleteSession) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn rename_chat(phone: State<'_, Phone>, request: RenameSession) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn update_memory(phone: State<'_, Phone>, request: UpdateMemory) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn update_skill(phone: State<'_, Phone>, request: UpdateSkill) -> tauri::Result<Skill> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn open_routine(phone: State<'_, Phone>, request: OpenCronChat) -> tauri::Result<String> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn update_routine(phone: State<'_, Phone>, request: UpdateCron) -> tauri::Result<()> {
    Ok(phone.current()?.call(&request).await?)
}

#[tauri::command]
async fn create_routine(phone: State<'_, Phone>, request: CreateCron) -> tauri::Result<String> {
    Ok(phone.current()?.call(&request).await?)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Tauri constructs its own HTTP client during iOS startup.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(dashboard::init())
        .plugin(files::init());
    builder
        .setup(|app| {
            app.manage(Mutex::new(None::<Follow>));
            app.manage(Phone::load(&app.path().app_data_dir()?)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            actions::devices,
            actions::profile,
            actions::dashboards,
            actions::graph,
            actions::grants,
            actions::credits,
            actions::usage,
            actions::owner_models,
            actions::permissions,
            actions::accounts,
            watch_approvals,
            actions::active_run,
            actions::session_files,
            actions::session_images,
            actions::sources,
            actions::context_usage,
            actions::search_apps,
            actions::memory_history,
            actions::improvements,
            actions::stop,
            actions::timezone,
            actions::search_sessions,
            actions::existing_sessions,
            actions::delete_turns_from,
            actions::steer_run,
            actions::steer_run_with,
            providers::connect_fastmail,
            actions::alerts_list,
            actions::alerts_read,
            actions::alerts_dismiss,
            actions::provider_auth,
            providers::connect_provider_auth,
            actions::disconnect_provider_auth,
            actions::routed_models,
            actions::secret_allows,
            actions::forget_secret_allow,
            actions::providers,
            actions::set_providers,
            actions::endpoints,
            actions::dictate,
            actions::secrets_list,
            actions::save_secret,
            actions::add_secret,
            actions::remove_secret,
            actions::active_runs,
            actions::remove_device,
            actions::delete_dashboard,
            actions::delete_memory,
            actions::delete_skill,
            actions::undo_skill,
            actions::run_routine,
            actions::delete_routine,
            actions::revoke,
            actions::create_hook,
            actions::update_hook,
            actions::delete_hook,
            actions::connect_app,
            actions::disconnect_app,
            actions::remove_account,
            actions::start_telegram_auth,
            actions::submit_telegram_code,
            actions::submit_telegram_password,
            actions::add_server,
            actions::connect_server,
            actions::remove_server,
            actions::rename_server,
            actions::curate,
            actions::improve,
            actions::pause_improvement,
            actions::set_model,
            actions::set_thinking,
            actions::save_entry,
            actions::delete_entry,
            actions::save_person,
            actions::delete_person,
            actions::query_dashboard_tool,
            dashboard::open_dashboard_page,
            actions::approve,
            actions::read_email,
            actions::choose_answer,
            actions::secret_answer,
            actions::save_permissions,
            actions::file_data,
            files::open_file,
            files::save_file,
            scan_assistant,
            invite,
            new_id,
            is_linked,
            removed,
            connect,
            chats,
            history_scope,
            history,
            steps::tool_details,
            suggestions,
            enable_webhook,
            bots,
            models,
            apps,
            mcps,
            memories,
            routines,
            skills,
            webhooks,
            create_bot,
            update_bot,
            delete_bot,
            pin_chat,
            archive_chat,
            read_chat,
            unread_chat,
            delete_chat,
            rename_chat,
            update_memory,
            update_skill,
            open_routine,
            update_routine,
            create_routine,
            send
        ])
        .run(tauri::generate_context!())
        .expect("mobile app startup failed");
}

#[cfg(test)]
#[path = "tests/connection.rs"]
mod connection_tests;
