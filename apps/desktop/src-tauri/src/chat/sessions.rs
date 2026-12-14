//! Commands for one-to-one chats: sending and rerunning prompts, following
//! runs, and listing, opening, renaming, pinning, sharing and deleting chats.

use crate::{
    center::{self, Chat, Shown},
    error::{DesktopError, Result, unknown_op},
    thingy::{BarEvent, DataImage, FileUpload, Pick, Sent, Service, Turn, chat_id},
};
use tauri::{State, WebviewWindow, ipc::Channel};
use thingy_proto::{
    CancelRun, Chart, ChartRange, DeleteSession, GetRouteCard, GetSessionAgents, GetSessionFiles,
    GetSessionSources, ListActiveRuns, PinSession, RenameSession, RouteCard, SentFiles, Session,
    SessionMatch, ShareSession, SharedLink, StockChart, TurnAgent, TurnSources, UnshareSession,
};
use uuid::Uuid;

#[tauri::command]
pub async fn send_prompt(
    window: WebviewWindow,
    thingy: Service<'_>,
    session: Option<String>,
    message: String,
    images: Vec<DataImage>,
    files: Vec<FileUpload>,
    on_event: Channel<BarEvent>,
) -> Result<String> {
    let sent = Sent {
        message,
        images,
        files,
        voice: None,
        spoken: false,
    };
    let session_id = chat_id(session.as_deref());
    // Made current before the run, so its own notices stay quiet.
    center::remember_for(
        &window,
        &thingy,
        Chat::Session(Some(session_id.to_string())),
    );
    thingy
        .post(session_id, sent, Pick::default(), on_event)
        .await?;
    Ok(session_id.to_string())
}

/// Sends the chat's `index`th prompt again on another model or thinking,
/// dropping it and the turns after it first: an admin's Rerun. An empty
/// `pick` is Retry, which anyone may use: the account's own pick.
#[tauri::command]
pub async fn rerun_prompt(
    window: WebviewWindow,
    thingy: Service<'_>,
    session: String,
    index: usize,
    pick: Pick,
    on_event: Channel<BarEvent>,
) -> Result<()> {
    center::remember_for(&window, &thingy, Chat::Session(Some(session.clone())));
    thingy.rerun(session, index, pick, on_event).await
}

#[tauri::command]
pub async fn active_run(thingy: Service<'_>, session: String) -> Result<Option<String>> {
    thingy.active_run(&session).await
}

/// The chats with a run going on, started here or on another device, by
/// session id. Empty from a server too old to say.
#[tauri::command]
pub async fn active_runs(thingy: Service<'_>) -> Result<Vec<String>> {
    match thingy.call(ListActiveRuns {}).await {
        Ok(runs) => Ok(runs.into_iter().map(|run| run.session_id).collect()),
        Err(e) if unknown_op(&e) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn follow_run(
    thingy: Service<'_>,
    run_id: String,
    on_event: Channel<BarEvent>,
) -> Result<()> {
    thingy.follow_run(run_id, on_event).await
}

#[tauri::command]
pub async fn cancel_run(thingy: Service<'_>, run_id: String) -> Result<()> {
    thingy.call(CancelRun { id: run_id }).await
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
    center::remember_for(&window, &thingy, Chat::Session(Some(id.clone())));
    thingy.history(id).await
}

/// The files other than pictures sent in a session, by the `at` of the
/// user turn they came with.
#[tauri::command]
pub async fn session_files(thingy: Service<'_>, id: String) -> Result<Vec<SentFiles>> {
    thingy.call(GetSessionFiles { session_id: id }).await
}

/// The web pages each turn of a session used, by the `at` of its user
/// turn, for the source chips under its reply.
#[tauri::command]
pub async fn session_sources(thingy: Service<'_>, id: String) -> Result<Vec<TurnSources>> {
    let session_id =
        Uuid::parse_str(&id).map_err(|_| DesktopError::BadRequest("not a chat".into()))?;
    thingy.call(GetSessionSources { session_id }).await
}

/// The agent each turn of session `id` ran as, by the `at` of its user turn.
#[tauri::command]
pub async fn session_agents(thingy: Service<'_>, id: String) -> Result<Vec<TurnAgent>> {
    thingy.call(GetSessionAgents { session_id: id }).await
}

#[tauri::command]
pub fn new_chat(window: WebviewWindow, thingy: Service<'_>) {
    center::remember_for(&window, &thingy, Chat::Session(None));
}

#[tauri::command]
pub async fn rename_session(thingy: Service<'_>, id: String, title: String) -> Result<()> {
    thingy.call(RenameSession { id, title }).await
}

#[tauri::command]
pub async fn pin_session(thingy: Service<'_>, id: String, pinned: bool) -> Result<()> {
    thingy.call(PinSession { id, pinned }).await
}

#[tauri::command]
pub async fn delete_session(
    thingy: Service<'_>,
    shown: State<'_, Shown>,
    id: String,
) -> Result<()> {
    thingy.call(DeleteSession { id: id.clone() }).await?;

    if let Ok(chat) = Uuid::parse_str(&id) {
        thingy.chats().forget(chat);
    }

    if thingy.session().as_deref() == Some(id.as_str()) {
        thingy.set_session(None);
    }

    shown.forget_session(&id);
    Ok(())
}

#[tauri::command]
pub async fn share_session(thingy: Service<'_>, id: String) -> Result<SharedLink> {
    thingy.call(ShareSession { id }).await
}

#[tauri::command]
pub async fn unshare_session(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(UnshareSession { id }).await
}

/// A stock chart over another range, for a chart's range buttons.
#[tauri::command]
pub async fn stock_chart(thingy: Service<'_>, symbol: String, range: ChartRange) -> Result<Chart> {
    thingy.call(StockChart { symbol, range }).await
}

/// The transit card a `get_route` call planned.
#[tauri::command]
pub async fn route_card(thingy: Service<'_>, call_id: String) -> Result<RouteCard> {
    thingy.call(GetRouteCard { call_id }).await
}
