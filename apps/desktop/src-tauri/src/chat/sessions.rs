//! Commands for one-to-one chats: sending and rerunning prompts, following
//! runs, and listing, opening, renaming, pinning, sharing and deleting chats.

use crate::{
    center::{self, Shown},
    chat::markdown,
    error::{DesktopError, Result, known, unknown_op},
    thingy::{
        BarEvent, DataImage, FileUpload, Retried, SavedPrompt, Sent, Service, Turn, chat_id,
        location, to_bar,
    },
};
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};
use tauri::{Manager, State, WebviewWindow, async_runtime::JoinHandle, ipc::Channel};
use thingy_desktop_core::thingy::{SyncStatus, image_uris, uploads};
use thingy_proto::{
    ApiError, ArchiveSession, CancelImageEdit, CancelRun, Chart, ChartRange, ChatPick,
    ContextUsage, DeleteSession, DeleteTurnsFrom, DistanceTo, DropSteer, DropSteerWith, EditImage,
    EditImageReply, FindPicture, FindSiteIcon, GetChatDraft, GetChatPick, GetContextUsage,
    GetRouteCard, GetSessionAgents, GetSessionFiles, GetSessionImageEdits, GetSessionMemories,
    GetSessionSources, GetShownCard, ImageEditBox, ImageEditPolygon, ImageExpandPadding,
    ListActiveRuns, Mention, PinSession, ReadSession, ReasoningLevel, RenameSession,
    ReorderPinnedSessions, RouteCard, RunningCommands, SentFiles, Session, SessionMatch,
    SetChatDraft, SetChatPick, ShownCard, SteerRun, SteerRunWith, Steered, StockChart, StopAgent,
    StudioImageEdit, TurnAgent, TurnMemories, TurnSources, UnreadSession, WatchCommands,
};
use uuid::Uuid;

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "a command's arguments are the keys the app invokes it with"
)]
pub async fn send_prompt(
    window: WebviewWindow,
    thingy: Service<'_>,
    session: Option<String>,
    message: String,
    images: Vec<DataImage>,
    files: Vec<FileUpload>,
    mentions: Vec<Mention>,
    thinking: Option<ReasoningLevel>,
    model: Option<String>,
    bot_id: Option<String>,
    on_event: Channel<BarEvent>,
) -> Result<String> {
    let sent = Sent {
        message,
        images,
        files,
        mentions,
        voice: None,
        spoken: false,
        screen: None,
        thinking,
        model,
        bot_id,
    };
    let session_id = chat_id(session.as_deref());
    // Made current before the run, so its own notices stay quiet.
    center::remember_for(&window, &thingy, Some(session_id.to_string()));
    location::before_message(window.app_handle(), &thingy).await;
    thingy
        .post(session_id, sent, to_bar(on_event, None))
        .await?;
    Ok(session_id.to_string())
}

const IMAGE_EDIT_TIMEOUT: Duration = Duration::from_secs(330);

/// Calls the selected image model directly on the server without running a chat LLM turn.
/// When the provider refuses or returns no image, answers with `failure` and saves no turn.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "a command's arguments are the keys the app invokes it with"
)]
pub async fn edit_image(
    window: WebviewWindow,
    thingy: Service<'_>,
    session: Option<String>,
    base_file_id: Option<String>,
    base_image: Option<DataImage>,
    guide_image: Option<DataImage>,
    reference_file_id: Option<String>,
    reference_image: Option<DataImage>,
    user_message: String,
    prompt: String,
    model: Option<String>,
    extra_models: Option<Vec<String>>,
    size: Option<String>,
    edit_boxes: Vec<ImageEditBox>,
    edit_polygons: Option<Vec<ImageEditPolygon>>,
    crop_edit: bool,
    expand_padding: Option<ImageExpandPadding>,
    name: Option<String>,
    mentions: Vec<Mention>,
    bot_id: Option<String>,
    request_id: Option<Uuid>,
    in_place: Option<bool>,
) -> Result<EditImageReply> {
    let session_id = chat_id(session.as_deref());
    let in_place = in_place.unwrap_or(false);
    let base_image = match base_image {
        Some(image) => image_uris(vec![image])?.into_iter().next(),
        None => None,
    };
    let guide_image = match guide_image {
        Some(image) => image_uris(vec![image])?.into_iter().next(),
        None => None,
    };
    let reference_image = match reference_image {
        Some(image) => image_uris(vec![image])?.into_iter().next(),
        None => None,
    };
    let reply = thingy
        .call_within(
            EditImage {
                session_id,
                request_id: request_id.unwrap_or_else(Uuid::new_v4),
                base_file_id,
                base_image,
                guide_image,
                user_message,
                prompt,
                model,
                size,
                edit_boxes,
                edit_polygons: edit_polygons.unwrap_or_default(),
                crop_edit,
                name,
                mentions,
                bot_id,
                reference_file_id,
                reference_image,
                expand_padding,
                extra_models: extra_models.unwrap_or_default(),
                in_place,
            },
            IMAGE_EDIT_TIMEOUT,
        )
        .await?;

    if reply.file.is_some() && (!in_place || reply.edits.is_empty()) {
        center::remember_for(&window, &thingy, Some(reply.session_id.to_string()));
        thingy.sync_now().await;
    }

    Ok(reply)
}

/// Silent Photo Studio image edits saved for session `id`, oldest first.
/// Empty when the server is older than in-place Studio edits.
#[tauri::command]
pub async fn session_image_edits(thingy: Service<'_>, id: Uuid) -> Result<Vec<StudioImageEdit>> {
    Ok(known(thingy.call(GetSessionImageEdits { session_id: id }).await)?.unwrap_or_default())
}

/// Cancels one in-flight Photo Studio image edit by `request_id`.
#[tauri::command]
pub async fn cancel_image_edit(thingy: Service<'_>, request_id: Uuid) -> Result<bool> {
    Ok(known(thingy.call(CancelImageEdit { request_id }).await)?.unwrap_or_default())
}

/// Sends the chat's prompt again, the one at `at` (the server's time for
/// it, once the chat has it) with words `text`, dropping it and the turns
/// after it first: Retry. The server picks the model, and the thinking
/// unless the user fixed it for the chat.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "a command's arguments are the keys the app invokes it with"
)]
pub async fn rerun_prompt(
    window: WebviewWindow,
    thingy: Service<'_>,
    session: String,
    at: Option<i64>,
    text: String,
    mentions: Vec<Mention>,
    thinking: Option<ReasoningLevel>,
    model: Option<String>,
    on_event: Channel<BarEvent>,
) -> Result<()> {
    center::remember_for(&window, &thingy, Some(session.clone()));
    location::before_message(window.app_handle(), &thingy).await;
    let prompt = Retried {
        at,
        text,
        mentions,
        thinking,
        model,
    };
    thingy.rerun(session, prompt, to_bar(on_event, None)).await
}

/// The prompts of a session as the server has them now, to find the time of
/// one sent just now before it is edited.
#[tauri::command]
pub async fn saved_prompts(thingy: Service<'_>, id: String) -> Result<Vec<SavedPrompt>> {
    thingy.saved_prompts(id).await
}

/// Drops the prompt sent at `timestamp` (the server's time for it) and every
/// turn after it, before an edited one goes out in its place.
#[tauri::command]
pub async fn delete_turns_from(thingy: Service<'_>, session: String, timestamp: i64) -> Result<()> {
    thingy
        .call(DeleteTurnsFrom {
            session_id: session,
            timestamp,
        })
        .await
}

#[tauri::command]
pub fn chat_sync_status(thingy: Service<'_>) -> SyncStatus {
    thingy.chats().sync_status()
}

/// A prompt the bar has just sent as cleaned HTML, drawn as a reply is but
/// keeping its line breaks.
#[tauri::command(async)]
pub fn prompt_markup(text: String) -> String {
    markdown::prompt_html(&text)
}

/// A Markdown file's text as cleaned HTML, for the side panel.
#[tauri::command(async)]
pub fn document_html(text: String) -> String {
    markdown::file_html(&text)
}

/// The run going on in a chat, with the routine label when a routine started it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ActiveRunInfo {
    pub id: String,
    pub scheduled: Option<String>,
}

#[tauri::command]
pub async fn active_run(thingy: Service<'_>, session: String) -> Result<Option<ActiveRunInfo>> {
    Ok(thingy
        .active_run_info(&session)
        .await?
        .map(|run| ActiveRunInfo {
            id: run.id,
            scheduled: run.scheduled,
        }))
}

/// The chats with a run going on, started here or on another device, by
/// session id. Empty from a server too old to say.
#[tauri::command]
pub async fn active_runs(thingy: Service<'_>) -> Result<Vec<String>> {
    let runs = known(thingy.call(ListActiveRuns {}).await)?.unwrap_or_default();
    Ok(runs.into_iter().map(|run| run.session_id).collect())
}

#[tauri::command]
pub async fn follow_run(
    thingy: Service<'_>,
    run_id: String,
    on_event: Channel<BarEvent>,
) -> Result<()> {
    thingy.follow_run(run_id, to_bar(on_event, None)).await
}

#[tauri::command]
pub async fn cancel_run(thingy: Service<'_>, run_id: String) -> Result<()> {
    thingy.call(CancelRun { id: run_id }).await
}

/// Stops one agent run `run_id` spawned, by its `spawn_agent` call; `false`
/// when it already ended or the server is older than agents.
#[tauri::command]
pub async fn stop_agent(thingy: Service<'_>, run_id: String, agent: String) -> Result<bool> {
    Ok(known(thingy.call(StopAgent { run_id, agent }).await)?.unwrap_or_default())
}

/// What became of a message sent into a running reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Steer {
    /// The reply reads it at its next step.
    Taken,
    /// The reply ended first: the bar sends it as a prompt.
    Ended,
    /// The server is older than sending into a reply.
    Unsupported,
}

/// Sends `message` into run `run_id`, answering once the run takes it.
#[tauri::command]
pub async fn steer_run(
    thingy: Service<'_>,
    run_id: String,
    message: String,
    mentions: Vec<Mention>,
) -> Result<Steer> {
    steered(
        thingy
            .call(SteerRun {
                run_id,
                message,
                mentions,
            })
            .await,
    )
}

/// Sends `message` with its images and files into run `run_id`, as
/// `steer_run` does; `steer_id` names it for `drop_steer_with`.
#[tauri::command]
pub async fn steer_run_with(
    thingy: Service<'_>,
    run_id: String,
    steer_id: Uuid,
    message: String,
    images: Vec<DataImage>,
    files: Vec<FileUpload>,
    mentions: Vec<Mention>,
) -> Result<Steer> {
    let request = SteerRunWith {
        run_id,
        id: steer_id,
        message,
        images: image_uris(images)?,
        files: uploads(files)?,
        mentions,
    };
    steered(thingy.call(request).await)
}

fn steered(answer: Result<Steered>) -> Result<Steer> {
    match answer {
        Ok(Steered::Taken {}) => Ok(Steer::Taken),
        Ok(Steered::Ended {}) => Ok(Steer::Ended),
        Err(e) if unknown_op(&e) => Ok(Steer::Unsupported),
        Err(e) => Err(e),
    }
}

/// What became of taking back a message sent into a running reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TakeBack {
    /// The reply will not read it.
    Dropped,
    /// None waited: the reply took it already, or ended.
    Missed,
    /// The server is older than taking one back.
    Unsupported,
}

/// Takes back `message`, sent into run `run_id`, before the run takes it.
#[tauri::command]
pub async fn drop_steer(thingy: Service<'_>, run_id: String, message: String) -> Result<TakeBack> {
    dropped(thingy.call(DropSteer { run_id, message }).await)
}

/// Takes back the message `steer_run_with` sent as `steer_id`.
#[tauri::command]
pub async fn drop_steer_with(
    thingy: Service<'_>,
    run_id: String,
    steer_id: Uuid,
) -> Result<TakeBack> {
    let request = DropSteerWith {
        run_id,
        id: steer_id,
    };
    dropped(thingy.call(request).await)
}

fn dropped(answer: Result<bool>) -> Result<TakeBack> {
    match answer {
        Ok(true) => Ok(TakeBack::Dropped),
        Ok(false) => Ok(TakeBack::Missed),
        Err(e) if unknown_op(&e) => Ok(TakeBack::Unsupported),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn list_sessions(thingy: Service<'_>) -> Result<Vec<Session>> {
    thingy.sessions().await
}

#[tauri::command]
pub async fn search_sessions(thingy: Service<'_>, query: String) -> Result<Vec<SessionMatch>> {
    thingy.search(query).await
}

#[tauri::command]
pub async fn open_session(
    window: WebviewWindow,
    thingy: Service<'_>,
    id: String,
) -> Result<Vec<Turn>> {
    // Made current before loading, so leaving the chat meanwhile is not undone.
    center::remember_for(&window, &thingy, Some(id.clone()));
    thingy.history(id).await
}

/// What each tool call of session `id` was called with, by call id, with
/// secrets blanked. Empty from a server that does not keep them.
#[tauri::command]
pub async fn session_tool_arguments(
    thingy: Service<'_>,
    id: String,
) -> Result<HashMap<String, String>> {
    Ok(thingy.tool_arguments(Uuid::parse_str(&id).ok()).await)
}

/// What the tool call of message `message` returned, with secrets blanked,
/// for a step whose output the server left out.
#[tauri::command]
pub async fn tool_output(thingy: Service<'_>, message: i64) -> Result<String> {
    thingy.tool_output(message).await
}

/// The icon the page of a linked `site` declares; `None` also from a server too old to look.
#[tauri::command]
pub async fn find_site_icon(thingy: Service<'_>, site: String) -> Result<Option<String>> {
    Ok(known(thingy.call(FindSiteIcon { site }).await)?.flatten())
}

/// The files other than pictures sent in a session, by the `at` of the
/// user turn they came with.
#[tauri::command]
pub async fn session_files(thingy: Service<'_>, id: String) -> Result<Vec<SentFiles>> {
    thingy.call(GetSessionFiles { session_id: id }).await
}

#[tauri::command]
pub async fn session_memories(thingy: Service<'_>, id: String) -> Result<Vec<TurnMemories>> {
    let session_id =
        Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;
    thingy.call(GetSessionMemories { session_id }).await
}

/// The web pages each turn of a session used, by the `at` of its user
/// turn, for the source chips under its reply.
#[tauri::command]
pub async fn session_sources(thingy: Service<'_>, id: String) -> Result<Vec<TurnSources>> {
    let session_id =
        Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;
    thingy.call(GetSessionSources { session_id }).await
}

/// How full the context of chat `id` is; `None` from a server too old to say,
/// or for a chat the server does not have yet.
#[tauri::command]
pub async fn context_usage(thingy: Service<'_>, id: String) -> Result<Option<ContextUsage>> {
    let session_id =
        Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;

    match thingy.call(GetContextUsage { session_id }).await {
        Ok(usage) => Ok(Some(usage)),
        Err(e) if unknown_op(&e) || matches!(e, DesktopError::Api(ApiError::NotFound {})) => {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The agent each turn of session `id` ran as, by the `at` of its user turn.
/// The stream of the open chat's running commands, at most one.
#[derive(Default)]
pub struct WatchedCommands(Mutex<Option<JoinHandle<()>>>);

/// Sends the commands still running in chat `id` into `on_event`, in place of
/// an earlier chat's; none for a server from before them.
#[tauri::command]
pub fn watch_commands(
    thingy: Service<'_>,
    watched: State<'_, WatchedCommands>,
    id: Uuid,
    on_event: Channel<RunningCommands>,
) {
    let thingy = thingy.inner().clone();
    let mut task = watched.0.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(old) = task.take() {
        old.abort();
    }

    *task = Some(tauri::async_runtime::spawn(async move {
        let shown: Result<()> = async {
            let mut events = thingy.stream(WatchCommands { session_id: id }).await?;

            while let Some(event) = events.next().await? {
                if on_event.send(event).is_err() {
                    break;
                }
            }

            Ok(())
        }
        .await;

        if let Err(error) = shown {
            log::debug!("following the chat's running commands: {error}");
        }

        // With no stream nothing is known to run.
        let _ = on_event.send(RunningCommands {
            commands: Vec::new(),
        });
    }));
}

/// Stops following the chat's commands.
#[tauri::command]
pub fn stop_watching_commands(watched: State<'_, WatchedCommands>) {
    let task = watched
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();

    if let Some(task) = task {
        task.abort();
    }
}

#[tauri::command]
pub async fn session_agents(thingy: Service<'_>, id: String) -> Result<Vec<TurnAgent>> {
    thingy.call(GetSessionAgents { session_id: id }).await
}

#[tauri::command]
pub fn new_chat(window: WebviewWindow, thingy: Service<'_>) {
    center::remember_for(&window, &thingy, None);
}

#[tauri::command]
pub async fn rename_session(thingy: Service<'_>, id: String, title: String) -> Result<()> {
    thingy.call(RenameSession { id, title }).await
}

#[tauri::command]
pub async fn pin_session(thingy: Service<'_>, id: String, pinned: bool) -> Result<()> {
    let chat = Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;

    // Shown at once: a list read meanwhile already has the pin.
    let ticket = thingy.chats().start_pin(chat, pinned);
    let answer = thingy.call(PinSession { id, pinned }).await;
    thingy
        .chats()
        .settle_pin(chat, ticket, answer.is_ok().then_some(pinned));

    answer
}

#[tauri::command]
pub async fn reorder_pinned_sessions(thingy: Service<'_>, ids: Vec<Uuid>) -> Result<()> {
    let ticket = thingy.chats().start_pin_order(&ids);
    let answer = match thingy.call(ReorderPinnedSessions { ids }).await {
        Ok(()) => Ok(()),
        Err(e) if unknown_op(&e) => Err(DesktopError::BadRequest(
            "Update your Thingy server to reorder pinned chats.".into(),
        )),
        Err(e) => Err(e),
    };
    thingy.chats().settle_pin_order(ticket, answer.is_ok());

    answer
}

/// The model and thinking level picked for chat `id` on any device.
#[tauri::command]
pub async fn chat_pick(thingy: Service<'_>, id: Uuid) -> Result<ChatPick> {
    thingy.call(GetChatPick { chat: id }).await
}

#[tauri::command]
pub async fn set_chat_pick(thingy: Service<'_>, id: Uuid, pick: ChatPick) -> Result<()> {
    thingy.call(SetChatPick { chat: id, pick }).await
}

/// The unsent message draft saved for chat `id` on any device.
#[tauri::command]
pub async fn chat_draft(thingy: Service<'_>, id: Uuid) -> Result<String> {
    thingy.call(GetChatDraft { chat: id }).await
}

#[tauri::command]
pub async fn set_chat_draft(thingy: Service<'_>, id: Uuid, draft: String) -> Result<()> {
    thingy.call(SetChatDraft { chat: id, draft }).await
}

#[tauri::command]
pub async fn archive_session(thingy: Service<'_>, id: String, archived: bool) -> Result<()> {
    let chat = Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;
    let request = ArchiveSession { id: chat, archived };

    match thingy.call(request).await {
        Ok(()) => {}
        Err(e) if unknown_op(&e) => {
            return Err(DesktopError::BadRequest(
                "Update your Thingy server to archive chats.".into(),
            ));
        }
        Err(e) => return Err(e),
    }

    thingy.chats().set_archived(chat, archived);
    Ok(())
}

#[tauri::command]
pub async fn read_session(thingy: Service<'_>, id: String) -> Result<()> {
    let chat = Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;

    match thingy.call(ReadSession { id: chat }).await {
        Ok(()) => thingy.chats().set_unread(chat, false),
        // A server too old to know marks nothing unread either.
        Err(e) if unknown_op(&e) => {}
        Err(e) => return Err(e),
    }

    Ok(())
}

#[tauri::command]
pub async fn unread_session(thingy: Service<'_>, id: String) -> Result<()> {
    let chat = Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;

    match thingy.call(UnreadSession { id: chat }).await {
        Ok(()) => {}
        Err(e) if unknown_op(&e) => {
            return Err(DesktopError::BadRequest(
                "Update your Thingy server to mark chats unread.".into(),
            ));
        }
        Err(e) => return Err(e),
    }

    thingy.chats().set_unread(chat, true);
    Ok(())
}

#[tauri::command]
pub async fn delete_session(
    app: tauri::AppHandle,
    thingy: Service<'_>,
    shown: State<'_, Shown>,
    id: String,
) -> Result<()> {
    thingy.call(DeleteSession { id: id.clone() }).await?;
    crate::notices::notify::dismiss_session(&app, &id);

    if let Ok(chat) = Uuid::parse_str(&id) {
        thingy.chats().forget(chat);
    }

    if thingy.session().as_deref() == Some(id.as_str()) {
        thingy.set_session(None);
    }

    shown.forget_session(&id);
    Ok(())
}

/// A stock chart over another range, for a chart's range buttons.
#[tauri::command]
pub async fn stock_chart(thingy: Service<'_>, symbol: String, range: ChartRange) -> Result<Chart> {
    thingy.call(StockChart { symbol, range }).await
}

/// A picture for a card of a reply that came without one.
#[tauri::command]
pub async fn find_picture(
    thingy: Service<'_>,
    title: String,
    url: String,
) -> Result<Option<String>> {
    thingy.call(FindPicture { title, url }).await
}

/// How many metres a card's place is from the user, when that is known.
#[tauri::command]
pub async fn distance_to(
    thingy: Service<'_>,
    latitude: f64,
    longitude: f64,
) -> Result<Option<u32>> {
    thingy
        .call(DistanceTo {
            latitude,
            longitude,
        })
        .await
}

/// The card of emails and files a `show` call put in the chat.
#[tauri::command]
pub async fn shown_card(thingy: Service<'_>, call_id: String) -> Result<ShownCard> {
    thingy.call(GetShownCard { call_id }).await
}

/// The transit card a `get_route` call planned.
#[tauri::command]
pub async fn route_card(thingy: Service<'_>, call_id: String) -> Result<RouteCard> {
    thingy.call(GetRouteCard { call_id }).await
}
