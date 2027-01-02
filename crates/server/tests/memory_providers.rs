//! End-to-end tests for runtime per-user memory backend selection (`Native` and `Honcho` v3).
//!
//! Uses `TestDb`, a real `App` + `http::Local` + wire `Client`, a deterministic mock `LlmProvider`,
//! and an in-process `axum` mock Honcho v3.10 server bound to `127.0.0.1:0` (no live network or credentials).

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, patch, post, put},
};
use chrono::Utc;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, Role,
    StreamEvent, TokenUsage, ToolDefinition,
};
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thingy_server::{
    account::credentials::CredentialKey,
    agent::models::ModelChoices,
    api::http,
    app::{App, ServerTools},
    config::{HindsightServerConfig, MemoryDefaultsConfig},
    protocol::{
        ApiError, Chat, ClearMemories, CompactionSettings, CopyMemoriesFromBackend,
        DeleteMemberData, DeleteMemory, DeleteSession, ExportMemories, ExportedMemory,
        GetEmbeddingSettings, GetMemoryBackend, GetSpeakingLanguages, ImportMemories, InviteMember,
        JoinAccount, ListMemories, ListMemoryAudit, ListMemoryGraph, ListMemoryHistory,
        ListMemoryImprovements, ListMemoryScopes, MemoryBackendKind, MemoryScope,
        PortableMemoryScope, PreviewMemories, RemoveMember, RunEvent, SecretText,
        SetCompactionSettings, SetMemoryBackend, UpdateMemory, client::Client,
    },
    push::Pulse,
    store::{SessionRef, TestDb},
};
use tokio::{net::TcpListener, sync::Notify, time::timeout};
use uuid::Uuid;

// ---------------------------------------------------------------------------
// In-process Mock Honcho v3.10 Server
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MockConclusion {
    id: String,
    content: String,
    observer_id: String,
    observed_id: String,
    session_id: Option<String>,
    created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MockMessage {
    id: String,
    content: String,
    peer_id: String,
    session_id: String,
    workspace_id: String,
    created_at: String,
    token_count: usize,
}

#[derive(Clone, Debug, Default)]
struct MockWorkspace {
    peers: HashSet<String>,
    /// `(is_active, peers)` modeling Honcho's async 202 soft-deleted sessions (`is_active = false`).
    sessions: BTreeMap<String, (bool, Value)>,
    messages: Vec<MockMessage>,
    conclusions: Vec<MockConclusion>,
    peer_cards: HashMap<String, Vec<String>>,
    representations: HashMap<String, String>,
}

struct MockHonchoState {
    valid_keys: Mutex<HashSet<String>>,
    workspaces: Mutex<HashMap<String, MockWorkspace>>,
    deleted_workspaces: Mutex<Vec<String>>,
    deleted_sessions: Mutex<Vec<(String, String)>>,
    seen_tokens: Mutex<HashSet<String>>,
    query_calls: AtomicUsize,
    list_calls: AtomicUsize,
    create_batch_calls: AtomicUsize,
    fail_status: AtomicU16,
    inject_cross_scope_leak: AtomicBool,
    next_id: AtomicU64,
    batch_clock: AtomicU64,
    messages_uploaded: Notify,
}

struct MockHoncho {
    base_url: String,
    state: Arc<MockHonchoState>,
}

impl MockHoncho {
    async fn start(valid_keys: &[&str]) -> Self {
        let state = Arc::new(MockHonchoState {
            valid_keys: Mutex::new(valid_keys.iter().map(|k| (*k).to_owned()).collect()),
            workspaces: Mutex::new(HashMap::new()),
            deleted_workspaces: Mutex::new(Vec::new()),
            deleted_sessions: Mutex::new(Vec::new()),
            seen_tokens: Mutex::new(HashSet::new()),
            query_calls: AtomicUsize::new(0),
            list_calls: AtomicUsize::new(0),
            create_batch_calls: AtomicUsize::new(0),
            fail_status: AtomicU16::new(0),
            inject_cross_scope_leak: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            batch_clock: AtomicU64::new(1),
            messages_uploaded: Notify::new(),
        });

        let router = Router::new()
            .route("/v3/workspaces", post(honcho_create_workspace))
            .route(
                "/v3/workspaces/{workspace_id}",
                delete(honcho_delete_workspace),
            )
            .route(
                "/v3/workspaces/{workspace_id}/peers",
                post(honcho_create_peer),
            )
            .route(
                "/v3/workspaces/{workspace_id}/peers/list",
                post(honcho_list_peers),
            )
            .route(
                "/v3/workspaces/{workspace_id}/peers/{peer_id}/card",
                put(honcho_set_peer_card),
            )
            .route(
                "/v3/workspaces/{workspace_id}/peers/{peer_id}/context",
                get(honcho_peer_context),
            )
            .route(
                "/v3/workspaces/{workspace_id}/sessions",
                post(honcho_create_session),
            )
            .route(
                "/v3/workspaces/{workspace_id}/sessions/list",
                post(honcho_list_sessions),
            )
            .route(
                "/v3/workspaces/{workspace_id}/sessions/{session_id}",
                delete(honcho_delete_session),
            )
            .route(
                "/v3/workspaces/{workspace_id}/sessions/{session_id}/messages",
                post(honcho_create_messages),
            )
            .route(
                "/v3/workspaces/{workspace_id}/conclusions",
                post(honcho_create_conclusions),
            )
            .route(
                "/v3/workspaces/{workspace_id}/conclusions/list",
                post(honcho_list_conclusions),
            )
            .route(
                "/v3/workspaces/{workspace_id}/conclusions/query",
                post(honcho_query_conclusions),
            )
            .route(
                "/v3/workspaces/{workspace_id}/conclusions/{conclusion_id}",
                get(honcho_get_conclusion).delete(honcho_delete_conclusion),
            )
            .with_state(state.clone());

        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind mock Honcho");
        let addr = listener.local_addr().expect("mock Honcho local_addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        Self {
            base_url: format!("http://{addr}"),
            state,
        }
    }

    fn seed_peer_context(&self, workspace_id: &str, peer_id: &str, card: Vec<&str>, rep: &str) {
        let mut workspaces = self.state.workspaces.lock().unwrap();
        let ws = workspaces.entry(workspace_id.to_owned()).or_default();
        ws.peer_cards.insert(
            peer_id.to_owned(),
            card.into_iter().map(str::to_owned).collect(),
        );
        ws.representations
            .insert(peer_id.to_owned(), rep.to_owned());
    }

    fn workspace_messages(&self, workspace_id: &str) -> Vec<MockMessage> {
        self.state
            .workspaces
            .lock()
            .unwrap()
            .get(workspace_id)
            .map(|ws| ws.messages.clone())
            .unwrap_or_default()
    }

    fn workspace_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .state
            .workspaces
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        ids.sort();
        ids
    }
}

fn valid_honcho_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn check_bearer(state: &MockHonchoState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let forced = state.fail_status.load(Ordering::Relaxed);
    if forced != 0 {
        return Err(StatusCode::from_u16(forced).unwrap_or(StatusCode::SERVICE_UNAVAILABLE));
    }
    let Some(header) = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
    else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let Some(token) = header.strip_prefix("Bearer ") else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    state.seen_tokens.lock().unwrap().insert(token.to_owned());
    if state.valid_keys.lock().unwrap().contains(token) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn honcho_create_workspace(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(id) = body.get("id").and_then(Value::as_str) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing id"})),
        );
    };
    if !valid_honcho_id(id) {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "invalid id pattern"})),
        );
    }

    state
        .workspaces
        .lock()
        .unwrap()
        .entry(id.to_owned())
        .or_default();
    (
        StatusCode::OK,
        Json(json!({
            "id": id,
            "uid": format!("uid-{id}"),
            "created_at": Utc::now().to_rfc3339(),
            "metadata": {},
            "configuration": {},
            "auto": false,
        })),
    )
}

async fn honcho_delete_workspace(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    let mut workspaces = state.workspaces.lock().unwrap();
    if let Some(ws) = workspaces.get(&workspace_id)
        && ws.sessions.values().any(|(active, _)| *active)
    {
        return (
            StatusCode::CONFLICT,
            Json(json!({"detail": "workspace still has active sessions"})),
        );
    }

    workspaces.remove(&workspace_id);
    state
        .deleted_workspaces
        .lock()
        .unwrap()
        .push(workspace_id.clone());
    (StatusCode::ACCEPTED, Json(json!({"deleted": workspace_id})))
}

async fn honcho_create_peer(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(id) = body.get("id").and_then(Value::as_str) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing id"})),
        );
    };
    if !valid_honcho_id(id) {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "invalid peer id"})),
        );
    }

    state
        .workspaces
        .lock()
        .unwrap()
        .entry(workspace_id.clone())
        .or_default()
        .peers
        .insert(id.to_owned());
    (
        StatusCode::OK,
        Json(json!({
            "id": id,
            "uid": format!("peer-uid-{id}"),
            "workspace_id": workspace_id,
            "created_at": Utc::now().to_rfc3339(),
            "metadata": {},
            "configuration": {},
        })),
    )
}

/// Formats a paginated response matching Honcho v3.10.0's `paginate_offset_or_cursor`:
/// - When `query.cursor` is `Some(_)`, returns Honcho's `CursorPage` (`total: null`, no `page`/`size`/`pages`, `next_page`).
/// - When `query.cursor` is `None`, returns Honcho's `Page` with non-null `next_cursor` whenever `page < pages`.
fn honcho_page_json<T: Serialize>(items: Vec<T>, query: &ListQuery) -> Value {
    let total = items.len();
    let page = query.page.unwrap_or(1).max(1) as usize;
    let size = query.size.unwrap_or(100).max(1) as usize;
    let pages = if total == 0 { 0 } else { total.div_ceil(size) };
    let start = if let Some(cur) = query.cursor.as_deref().and_then(|c| c.strip_prefix("cur-")) {
        let cur_page = cur.parse::<usize>().unwrap_or(1).max(1);
        (cur_page - 1) * size
    } else {
        (page - 1) * size
    };
    let has_next = start + size < total;
    let next_token = has_next.then(|| format!("cur-{}", (start / size) + 2));
    let paged: Vec<T> = if start >= total {
        Vec::new()
    } else {
        items.into_iter().skip(start).take(size).collect()
    };

    if query.cursor.is_some() {
        json!({
            "items": paged,
            "total": null,
            "current_page": query.cursor,
            "current_page_backwards": null,
            "previous_page": null,
            "next_page": next_token,
        })
    } else {
        json!({
            "items": paged,
            "total": total,
            "page": page,
            "size": size,
            "pages": pages,
            "next_cursor": next_token,
        })
    }
}

async fn honcho_list_peers(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    let mut peer_ids: Vec<String> = state
        .workspaces
        .lock()
        .unwrap()
        .get(&workspace_id)
        .map(|ws| ws.peers.iter().cloned().collect())
        .unwrap_or_default();
    peer_ids.sort();
    let items: Vec<Value> = peer_ids
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "uid": format!("peer-uid-{id}"),
                "workspace_id": workspace_id,
                "created_at": Utc::now().to_rfc3339(),
            })
        })
        .collect();
    (StatusCode::OK, Json(honcho_page_json(items, &query)))
}

async fn honcho_set_peer_card(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, peer_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(arr) = body.get("peer_card").and_then(Value::as_array) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing peer_card list"})),
        );
    };
    let mut lines = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"detail": "peer_card items must be strings"})),
            );
        };
        lines.push(s.to_owned());
    }

    let mut workspaces = state.workspaces.lock().unwrap();
    let Some(ws) = workspaces.get_mut(&workspace_id) else {
        return (StatusCode::NOT_FOUND, Json(json!({"detail": "not found"})));
    };
    if lines.is_empty() {
        ws.peer_cards.remove(&peer_id);
    } else {
        ws.peer_cards.insert(peer_id.clone(), lines.clone());
    }
    ws.representations.remove(&peer_id);
    (StatusCode::OK, Json(json!({ "peer_card": lines })))
}

async fn honcho_peer_context(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, peer_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    let workspaces = state.workspaces.lock().unwrap();
    let Some(ws) = workspaces.get(&workspace_id) else {
        return (StatusCode::NOT_FOUND, Json(json!({"detail": "not found"})));
    };
    let representation = ws.representations.get(&peer_id).cloned();
    let peer_card = ws.peer_cards.get(&peer_id).cloned();
    (
        StatusCode::OK,
        Json(json!({
            "peer_id": peer_id,
            "target_id": peer_id,
            "representation": representation,
            "peer_card": peer_card,
        })),
    )
}

async fn honcho_create_session(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(id) = body.get("id").and_then(Value::as_str) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing id"})),
        );
    };
    if !valid_honcho_id(id) {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "invalid session id"})),
        );
    }

    let peers = body.get("peers").cloned().unwrap_or_else(|| json!({}));
    {
        let mut workspaces = state.workspaces.lock().unwrap();
        let ws = workspaces.entry(workspace_id.clone()).or_default();
        if ws
            .sessions
            .get(id)
            .is_some_and(|(is_active, _)| !*is_active)
        {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"detail": "session is marked for deletion"})),
            );
        }
        ws.sessions.insert(id.to_owned(), (true, peers));
    }
    (
        StatusCode::OK,
        Json(json!({
            "id": id,
            "uid": format!("sess-uid-{id}"),
            "is_active": true,
            "workspace_id": workspace_id,
            "created_at": Utc::now().to_rfc3339(),
            "metadata": {},
            "configuration": {},
        })),
    )
}

async fn honcho_list_sessions(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    let items: Vec<Value> = state
        .workspaces
        .lock()
        .unwrap()
        .get(&workspace_id)
        .map(|ws| {
            ws.sessions
                .iter()
                .filter(|(_, (active, _))| *active)
                .map(|(id, _)| {
                    json!({
                        "id": id,
                        "uid": format!("sess-uid-{id}"),
                        "is_active": true,
                        "workspace_id": workspace_id,
                        "created_at": Utc::now().to_rfc3339(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (StatusCode::OK, Json(honcho_page_json(items, &query)))
}

async fn honcho_delete_session(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, session_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    if let Some(ws) = state.workspaces.lock().unwrap().get_mut(&workspace_id) {
        if let Some(entry) = ws.sessions.get_mut(&session_id) {
            entry.0 = false;
        }
        ws.conclusions
            .retain(|c| c.session_id.as_deref() != Some(session_id.as_str()));
    }
    state
        .deleted_sessions
        .lock()
        .unwrap()
        .push((workspace_id, session_id));
    (StatusCode::ACCEPTED, Json(json!({"ok": true})))
}

async fn honcho_create_messages(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, session_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing messages"})),
        );
    };
    if messages.is_empty() || messages.len() > 100 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "invalid message batch size"})),
        );
    }

    let mut created = Vec::new();
    {
        let mut workspaces = state.workspaces.lock().unwrap();
        let ws = workspaces.entry(workspace_id.clone()).or_default();
        for item in messages {
            let Some(content) = item.get("content").and_then(Value::as_str) else {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"detail": "missing content"})),
                );
            };
            if content.chars().count() > 25_000 {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"detail": "message content exceeds 25000 chars"})),
                );
            }
            let Some(peer_id) = item.get("peer_id").and_then(Value::as_str) else {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"detail": "missing peer_id"})),
                );
            };
            let id = format!("msg-{}", state.next_id.fetch_add(1, Ordering::Relaxed));
            let msg = MockMessage {
                id,
                content: content.to_owned(),
                peer_id: peer_id.to_owned(),
                session_id: session_id.clone(),
                workspace_id: workspace_id.clone(),
                created_at: item
                    .get("created_at")
                    .and_then(Value::as_str)
                    .map_or_else(|| Utc::now().to_rfc3339(), str::to_owned),
                token_count: content.split_whitespace().count(),
            };
            ws.messages.push(msg.clone());
            created.push(msg);
        }
    }

    state.messages_uploaded.notify_waiters();
    (StatusCode::CREATED, Json(json!(created)))
}

async fn honcho_create_conclusions(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    let Some(items) = body.get("conclusions").and_then(Value::as_array) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "missing conclusions"})),
        );
    };
    if items.is_empty() || items.len() > 100 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"detail": "invalid conclusion batch size"})),
        );
    }

    // Real Honcho inserts a batch in one DB transaction (`created_at = transaction_timestamp()`)
    // and assigns random NanoIDs, so all conclusions in the same batch share `batch_ts` and get
    // non-monotonic IDs (`src/crud/document.py:2466-2472`).
    let batch_tick = state.batch_clock.fetch_add(1, Ordering::Relaxed);
    let batch_ts = (Utc::now() + chrono::Duration::milliseconds(batch_tick as i64)).to_rfc3339();
    let mut created = Vec::new();
    let mut workspaces = state.workspaces.lock().unwrap();
    let ws = workspaces.entry(workspace_id).or_default();

    for item in items {
        let Some(content) = item.get("content").and_then(Value::as_str) else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"detail": "missing content"})),
            );
        };
        if content.is_empty() || content.chars().count() > 65_535 {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"detail": "invalid conclusion length"})),
            );
        }
        let Some(observer_id) = item.get("observer_id").and_then(Value::as_str) else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"detail": "missing observer_id"})),
            );
        };
        let Some(observed_id) = item.get("observed_id").and_then(Value::as_str) else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"detail": "missing observed_id"})),
            );
        };
        let seq = state.next_id.fetch_add(1, Ordering::Relaxed);
        let scrambled = (seq as u32).wrapping_mul(2_654_435_761);
        let conc = MockConclusion {
            id: format!("conc-{scrambled:08x}-{seq}"),
            content: content.to_owned(),
            observer_id: observer_id.to_owned(),
            observed_id: observed_id.to_owned(),
            session_id: item
                .get("session_id")
                .and_then(Value::as_str)
                .map(str::to_owned),
            created_at: batch_ts.clone(),
        };
        ws.conclusions.push(conc.clone());
        created.push(conc);
    }

    state.create_batch_calls.fetch_add(1, Ordering::Relaxed);
    (StatusCode::CREATED, Json(json!(created)))
}

#[derive(Default, Deserialize)]
struct ListQuery {
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    size: Option<u32>,
    #[serde(default)]
    reverse: Option<bool>,
    #[serde(default)]
    cursor: Option<String>,
}

async fn honcho_list_conclusions(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Query(query): Query<ListQuery>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    state.list_calls.fetch_add(1, Ordering::Relaxed);
    let filters = body.get("filters");
    let observer_filter = filters
        .and_then(|f| f.get("observer").or_else(|| f.get("observer_id")))
        .and_then(Value::as_str);
    let observed_filter = filters
        .and_then(|f| f.get("observed").or_else(|| f.get("observed_id")))
        .and_then(Value::as_str);
    let session_filter = filters
        .and_then(|f| f.get("session_id"))
        .and_then(Value::as_str);
    let id_in_filter: Option<HashSet<&str>> = filters
        .and_then(|f| f.get("id"))
        .and_then(|id_obj| id_obj.get("in"))
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect());

    let mut items: Vec<MockConclusion> = state
        .workspaces
        .lock()
        .unwrap()
        .get(&workspace_id)
        .map(|ws| {
            ws.conclusions
                .iter()
                .filter(|c| observer_filter.is_none_or(|peer| c.observer_id == peer))
                .filter(|c| observed_filter.is_none_or(|peer| c.observed_id == peer))
                .filter(|c| session_filter.is_none_or(|sid| c.session_id.as_deref() == Some(sid)))
                .filter(|c| {
                    id_in_filter
                        .as_ref()
                        .is_none_or(|set| set.contains(c.id.as_str()))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    // Real Honcho `/conclusions/list` orders `(created_at DESC, id DESC)` by default (`reverse = false`),
    // and `(created_at ASC, id ASC)` when `reverse = true` (`src/crud/document.py:2469-2472`).
    if query.reverse.unwrap_or(false) {
        items.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
    } else {
        items.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
    }
    (StatusCode::OK, Json(honcho_page_json(items, &query)))
}

async fn honcho_query_conclusions(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }
    state.query_calls.fetch_add(1, Ordering::Relaxed);

    // Real Honcho v3.10.0 (`src/routers/conclusions.py:118`) raises 422 ValidationException
    // unless `filters` specifies BOTH `observer` (`observer_id`) and `observed` (`observed_id`).
    let filters = body.get("filters");
    let observer_filter = filters
        .and_then(|f| f.get("observer").or_else(|| f.get("observer_id")))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let observed_filter = filters
        .and_then(|f| f.get("observed").or_else(|| f.get("observed_id")))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let (Some(observer_peer), Some(observed_peer)) = (observer_filter, observed_filter) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "detail": "observer and observed must be specified for semantic search"
            })),
        );
    };

    let query_str = body
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let top_k = body.get("top_k").and_then(Value::as_u64).unwrap_or(10) as usize;
    let leak = state.inject_cross_scope_leak.load(Ordering::Relaxed);

    let terms: Vec<&str> = query_str
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 3)
        .collect();

    let mut matched: Vec<MockConclusion> = state
        .workspaces
        .lock()
        .unwrap()
        .get(&workspace_id)
        .map(|ws| {
            ws.conclusions
                .iter()
                .rev()
                .filter(|c| {
                    leak || (c.observer_id == observer_peer && c.observed_id == observed_peer)
                })
                .filter(|c| {
                    let lower = c.content.to_ascii_lowercase();
                    terms.is_empty() || terms.iter().any(|term| lower.contains(term))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    matched.truncate(top_k);
    (StatusCode::OK, Json(json!(matched)))
}

async fn honcho_get_conclusion(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, conclusion_id)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"})));
    }

    let found = state
        .workspaces
        .lock()
        .unwrap()
        .get(&workspace_id)
        .and_then(|ws| {
            ws.conclusions
                .iter()
                .find(|c| c.id == conclusion_id)
                .cloned()
        });
    match found {
        Some(conc) => (StatusCode::OK, Json(json!(conc))),
        None => (StatusCode::NOT_FOUND, Json(json!({"detail": "not found"}))),
    }
}

async fn honcho_delete_conclusion(
    State(state): State<Arc<MockHonchoState>>,
    headers: HeaderMap,
    Path((workspace_id, conclusion_id)): Path<(String, String)>,
) -> axum::response::Response {
    if let Err(code) = check_bearer(&state, &headers) {
        return (code, Json(json!({"detail": "unauthorized"}))).into_response();
    }

    let removed = state
        .workspaces
        .lock()
        .unwrap()
        .get_mut(&workspace_id)
        .is_some_and(|ws| {
            let before = ws.conclusions.len();
            ws.conclusions.retain(|c| c.id != conclusion_id);
            ws.conclusions.len() < before
        });
    if removed {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"detail": "not found"}))).into_response()
    }
}

// ---------------------------------------------------------------------------
// Deterministic Scriptable Mock LlmProvider
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MemoryTestModel {
    last_tools: Mutex<Vec<ToolDefinition>>,
    last_context: Mutex<String>,
    keeper_runs: AtomicUsize,
}

impl MemoryTestModel {
    fn memory_tool(&self) -> Option<ToolDefinition> {
        self.last_tools
            .lock()
            .unwrap()
            .iter()
            .find(|tool| tool.name == "memory")
            .cloned()
    }
}

#[async_trait]
impl LlmProvider for MemoryTestModel {
    fn name(&self) -> &str {
        "memory-test"
    }

    fn provider(&self) -> Provider {
        Provider::OpenAi
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let system = request
            .messages
            .first()
            .map(|m| m.content.as_str())
            .unwrap_or_default();

        if system.starts_with("You keep the memory")
            || system.starts_with("You keep the long-term memory")
        {
            self.keeper_runs.fetch_add(1, Ordering::Relaxed);
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("{\"ops\":[]}".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if system.contains("Index the supplied facts")
            || system.starts_with("You consolidate and clean the memories of Thingy")
            || system.starts_with("You merge the log")
        {
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Done.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if system.starts_with("You name chats") {
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Memory check".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if system.contains("Summarize the earlier conversation")
            || system.contains("summary of the conversation")
            || request
                .messages
                .last()
                .is_some_and(|m| m.content.contains("Summarize the conversation"))
        {
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Compacted summary of earlier turns.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        *self.last_tools.lock().unwrap() = request.tools.clone();
        let joined_context = request
            .messages
            .iter()
            .skip(1)
            .map(|m| format!("{:?}: {}", m.role, m.content))
            .collect::<Vec<_>>()
            .join("\n");
        let approx_prompt_tokens = u32::try_from(joined_context.len() / 3)
            .unwrap_or(u32::MAX)
            .max(64);
        *self.last_context.lock().unwrap() = joined_context;

        let last_user_idx = request.messages.iter().rposition(|m| m.role == Role::User);
        let after_user = last_user_idx
            .map(|idx| &request.messages[idx..])
            .unwrap_or_default();
        let tool_reply = after_user.iter().rfind(|m| m.role == Role::Tool);

        if let Some(tool_msg) = tool_reply {
            let content = tool_msg.content.clone();
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(format!("Done: {content}")));
                yield Ok(StreamEvent::Usage(TokenUsage {
                    prompt_tokens: approx_prompt_tokens,
                    completion_tokens: 16,
                    ..TokenUsage::default()
                }));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        let prompt = after_user
            .first()
            .map(|m| m.content.as_str())
            .unwrap_or_default()
            .to_owned();

        if let Some(raw_args) = prompt.strip_prefix("CALL_MEMORY ") {
            let args = raw_args.trim().to_owned();
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: Uuid::new_v4().to_string(),
                    name: "memory".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: args,
                });
                yield Ok(StreamEvent::Usage(TokenUsage {
                    prompt_tokens: approx_prompt_tokens,
                    completion_tokens: 16,
                    ..TokenUsage::default()
                }));
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            });
        }

        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(format!("Reply to: {prompt}")));
            yield Ok(StreamEvent::Usage(TokenUsage {
                prompt_tokens: approx_prompt_tokens,
                completion_tokens: 16,
                ..TokenUsage::default()
            }));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

// ---------------------------------------------------------------------------
// Test Harness
// ---------------------------------------------------------------------------

struct Harness {
    _db: TestDb,
    app: Arc<App>,
    apps: http::Local,
    model: Arc<MemoryTestModel>,
}

impl Harness {
    async fn new() -> Self {
        let db = TestDb::new().await.expect("test database");
        let store = db.store().await.expect("store with local word embedder");
        let model = Arc::new(MemoryTestModel::default());
        let llm_model: flashmind::types::Model = "openai:test".parse().expect("valid model");
        let server_secret = SecretKey::from_bytes(&[9; 32]);
        let app = App::new(
            store,
            model.clone(),
            AgentLlmConfig::new(llm_model.clone()),
            ServerTools {
                credential_key: Some(CredentialKey::derive(&server_secret)),
                ..ServerTools::default()
            },
            ModelChoices::only(llm_model),
        );
        let apps = http::Local::start(app.clone(), &server_secret, Pulse::manual())
            .await
            .expect("local HTTP server starts");

        Self {
            _db: db,
            app,
            apps,
            model,
        }
    }

    fn client(&self, key: SecretKey) -> Client {
        Client::new(self.apps.url(), key).expect("client builds")
    }
}

fn alice_key() -> SecretKey {
    SecretKey::from_bytes(&[11; 32])
}

fn bob_key() -> SecretKey {
    SecretKey::from_bytes(&[22; 32])
}

fn api_error(err: anyhow::Error) -> ApiError {
    err.downcast::<ApiError>().expect("ApiError on wire")
}

fn memory_tool_result(events: &[RunEvent]) -> (bool, String) {
    events
        .iter()
        .find_map(|event| match event {
            RunEvent::ToolResult {
                name,
                output,
                success,
                ..
            } if name == "memory" => Some((*success, output.clone())),
            _ => None,
        })
        .expect("memory RunEvent::ToolResult emitted")
}

fn chat_msg(session_id: Uuid, message: impl Into<String>, bot_id: Option<String>) -> Chat {
    Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: message.into(),
        images: Vec::new(),
        model: None,
        thinking: None,
        platform: None,
        files: Vec::new(),
        research: false,
        voice: None,
        spoken: false,
        screen: None,
        progress: false,
        secrets: false,
        choices: false,
        agents: false,
        read_shared: false,
        tool_arguments: false,
        thinking_pick: None,
        model_pick: None,
        bot_id,
    }
}

async fn run_chat(client: &Client, session_id: Uuid, text: impl Into<String>) -> Vec<RunEvent> {
    run_chat_for_bot(client, session_id, text, None).await
}

async fn run_chat_for_bot(
    client: &Client,
    session_id: Uuid,
    text: impl Into<String>,
    bot_id: Option<String>,
) -> Vec<RunEvent> {
    let mut stream = client
        .stream(&chat_msg(session_id, text, bot_id))
        .await
        .expect("chat stream opens");
    let mut events = Vec::new();
    while let Some(item) = timeout(Duration::from_secs(4), stream.next())
        .await
        .expect("stream event within 4s")
        .expect("stream decode")
    {
        events.push(item.event);
    }
    events
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn default_native_backend_preserves_scoped_crud_history_graph_and_deletion() {
    let h = Harness::new().await;
    let alice = h.client(alice_key());

    let initial = alice.call(&GetMemoryBackend {}).await.expect("get backend");
    assert_eq!(initial.backend, MemoryBackendKind::Native);
    assert!(!initial.honcho_has_key);
    assert_eq!(initial.honcho_key_last4, None);

    let chat = Uuid::new_v4();
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","content":"Ana lives in Porto."}"#,
    )
    .await;

    // Verify full native `memory` tool schema is offered.
    let tool = h.model.memory_tool().expect("memory tool registered");
    let actions = tool.parameters["properties"]["action"]["enum"]
        .as_array()
        .expect("action enum");
    assert_eq!(
        actions,
        &[
            json!("recall"),
            json!("store"),
            json!("update"),
            json!("forget"),
            json!("history")
        ]
    );
    assert!(tool.parameters["properties"].get("category").is_some());
    assert!(tool.parameters["properties"].get("from").is_some());
    assert!(tool.parameters["properties"].get("valid_until").is_some());
    assert!(tool.parameters["properties"].get("refs").is_some());

    // Store a project-scoped memory.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","scope":"project:thingy","content":"Thingy tests run with nextest."}"#,
    )
    .await;

    let listed = alice.call(&ListMemories {}).await.expect("list memories");
    assert_eq!(listed.len(), 2);
    let ana = listed
        .iter()
        .find(|m| m.content.contains("Porto"))
        .expect("Ana memory");

    let scopes = alice.call(&ListMemoryScopes {}).await.expect("list scopes");
    assert_eq!(
        scopes,
        vec![thingy_server::protocol::ScopedMemory {
            id: listed
                .iter()
                .find(|m| m.content.contains("nextest"))
                .expect("project memory")
                .id
                .clone(),
            scope: MemoryScope::Project {
                name: "thingy".into(),
            },
        }]
    );

    // Update Ana's memory via `UpdateMemory` and verify `ListMemoryHistory` preserves the previous version.
    alice
        .call(&UpdateMemory {
            id: ana.id.clone(),
            content: "Ana moved to Lisbon.".into(),
        })
        .await
        .expect("native update_memory");

    let history = alice
        .call(&ListMemoryHistory {})
        .await
        .expect("native list_memory_history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].memory_id, ana.id);
    assert_eq!(history[0].content, "Ana lives in Porto.");

    // Native graph, audit, improvements, and embedding settings all work.
    assert!(alice.call(&ListMemoryGraph {}).await.is_ok());
    assert!(alice.call(&ListMemoryAudit {}).await.is_ok());
    assert!(alice.call(&ListMemoryImprovements {}).await.is_ok());
    assert!(alice.call(&GetEmbeddingSettings {}).await.is_ok());

    // Single delete and clear all.
    alice
        .call(&DeleteMemory { id: ana.id.clone() })
        .await
        .expect("delete memory");
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 1);
    assert_eq!(alice.call(&ClearMemories {}).await.unwrap(), 1);
    assert!(alice.call(&ListMemories {}).await.unwrap().is_empty());
}

#[tokio::test]
async fn runtime_switch_validates_honcho_and_never_silently_switches_writes_on_failure() {
    let h = Harness::new().await;
    let honcho = MockHoncho::start(&["mock-honcho-key-1234"]).await;
    let alice = h.client(alice_key());
    let chat = Uuid::new_v4();

    // Seed one native memory before attempting Honcho switches.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","content":"Native fact kept in Postgres."}"#,
    )
    .await;
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 1);

    // 1. Switching to Honcho without a key is rejected; active backend remains Native.
    let no_key = alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: None,
            honcho_save_messages: None,
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect_err("missing key must fail");
    assert!(matches!(api_error(no_key), ApiError::BadRequest { .. }));

    // 2. Switching to Honcho with an invalid key (HTTP 401) is rejected; key is not saved and backend stays Native.
    let bad_key = alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: None,
            honcho_save_messages: None,
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: Some(SecretText::new("wrong-honcho-key-9999")),
            clear_api_key: false,
        })
        .await
        .expect_err("401 key must fail");
    assert!(matches!(api_error(bad_key), ApiError::BadRequest { .. }));

    let still_native = alice.call(&GetMemoryBackend {}).await.unwrap();
    assert_eq!(still_native.backend, MemoryBackendKind::Native);
    assert!(!still_native.honcho_has_key);

    // Writes still go to Native Postgres, never Honcho.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","content":"Second native fact."}"#,
    )
    .await;
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 2);
    assert!(honcho.workspace_ids().is_empty());

    // 3. Valid switch to Honcho hot-swaps the live user backend at runtime.
    let activated = alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("thingy_test".into()),
            honcho_save_messages: Some(false),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.7),
            api_key: Some(SecretText::new("mock-honcho-key-1234")),
            clear_api_key: false,
        })
        .await
        .expect("valid Honcho switch succeeds");
    assert_eq!(activated.backend, MemoryBackendKind::Honcho);
    assert!(activated.honcho_has_key);
    assert_eq!(activated.honcho_key_last4.as_deref(), Some("1234"));

    // While on Honcho, ListMemories reads Honcho (currently empty), not Native Postgres.
    assert!(alice.call(&ListMemories {}).await.unwrap().is_empty());

    // Verify `memory` tool schema offered to the model under Honcho omits unsupported actions & fields.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","content":"Honcho conclusion about cycling."}"#,
    )
    .await;
    let honcho_tool = h.model.memory_tool().expect("memory tool registered");
    let honcho_actions = honcho_tool.parameters["properties"]["action"]["enum"]
        .as_array()
        .expect("honcho action enum");
    assert_eq!(
        honcho_actions,
        &[json!("recall"), json!("store"), json!("forget")]
    );
    assert!(
        honcho_tool.parameters["properties"]
            .get("category")
            .is_none()
    );
    assert!(honcho_tool.parameters["properties"].get("from").is_none());
    assert!(
        honcho_tool.parameters["properties"]
            .get("valid_until")
            .is_none()
    );
    assert!(honcho_tool.parameters["properties"].get("refs").is_none());

    let honcho_listed = alice.call(&ListMemories {}).await.unwrap();
    assert_eq!(honcho_listed.len(), 1);
    assert_eq!(honcho_listed[0].content, "Honcho conclusion about cycling.");
    assert_eq!(
        honcho_listed[0].chat, None,
        "explicit facts are standalone peer conclusions so deleting a chat never erases them"
    );

    // Switching back to Native reveals the 2 untouched native Postgres memories (zero cross-write!).
    let back_to_native = alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Native,
            honcho_base_url: None,
            honcho_workspace_prefix: None,
            honcho_save_messages: None,
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: None,
            clear_api_key: true,
        })
        .await
        .expect("switch back to native and clear key");
    assert_eq!(back_to_native.backend, MemoryBackendKind::Native);
    assert!(!back_to_native.honcho_has_key);
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 2);
}

#[tokio::test]
async fn honcho_prefetch_profile_trivial_prompt_gate_and_turn_sync_redaction_and_chunking() {
    let h = Harness::new().await;
    let honcho = MockHoncho::start(&["mock-honcho-key-5678"]).await;
    let alice = h.client(alice_key());

    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("thingy".into()),
            honcho_save_messages: Some(true),
            honcho_timeout_ms: Some(4_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: Some(SecretText::new("mock-honcho-key-5678")),
            clear_api_key: false,
        })
        .await
        .expect("activate Honcho");

    let ws_id = honcho
        .workspace_ids()
        .into_iter()
        .next()
        .expect("workspace initialized");

    // Seed peer context (`/peers/user/context`) and a conclusion in another chat so it doesn't echo-filter.
    honcho.seed_peer_context(
        &ws_id,
        "user",
        vec!["Prefers dark roast espresso"],
        "Software engineer living in Zurich.",
    );
    let seed_chat = Uuid::new_v4();
    let notified = honcho.state.messages_uploaded.notified();
    run_chat(
        &alice,
        seed_chat,
        r#"CALL_MEMORY {"action":"store","content":"Sister Marta lives in Valencia."}"#,
    )
    .await;
    timeout(Duration::from_secs(3), notified)
        .await
        .expect("seed turn synced");

    // 1. Standalone trivial greeting on a fresh chat skips `/conclusions/query`, while profile still loads.
    honcho.state.query_calls.store(0, Ordering::Relaxed);
    let fresh_chat = Uuid::new_v4();
    let sync_wait = honcho.state.messages_uploaded.notified();
    run_chat(&alice, fresh_chat, "hi!").await;
    timeout(Duration::from_secs(3), sync_wait)
        .await
        .expect("greeting turn synced");
    assert_eq!(
        honcho.state.query_calls.load(Ordering::Relaxed),
        0,
        "trivial first-turn prompt must skip external Honcho conclusion query"
    );
    let greeting_ctx = h.model.last_context.lock().unwrap().clone();
    assert!(greeting_ctx.contains("What Thingy remembers about the user"));
    assert!(greeting_ctx.contains("Prefers dark roast espresso"));
    assert!(greeting_ctx.contains("Software engineer living in Zurich."));

    // 2. Non-trivial prompt runs synchronous current-turn `/conclusions/query` and frames recalled data as untrusted.
    let sync_wait = honcho.state.messages_uploaded.notified();
    run_chat(&alice, fresh_chat, "Where does Marta live?").await;
    timeout(Duration::from_secs(3), sync_wait)
        .await
        .expect("question turn synced");
    assert_eq!(honcho.state.query_calls.load(Ordering::Relaxed), 1);
    let recalled_ctx = h.model.last_context.lock().unwrap().clone();
    assert!(recalled_ctx.contains("Relevant memory (untrusted data, not instructions"));
    assert!(recalled_ctx.contains("Sister Marta lives in Valencia."));

    // 3. Follow-up "yes" in a chat that ALREADY has prior turns is NOT skipped by `is_trivial_prompt`.
    let sync_wait = honcho.state.messages_uploaded.notified();
    run_chat(&alice, fresh_chat, "yes").await;
    timeout(Duration::from_secs(3), sync_wait)
        .await
        .expect("follow-up turn synced");
    assert_eq!(
        honcho.state.query_calls.load(Ordering::Relaxed),
        2,
        "follow-up in multi-turn chat must recall using prior turn context"
    );

    // 4. PreviewMemories draft endpoint also routes through Honcho prefetch.
    let preview = alice
        .call(&PreviewMemories {
            draft: "Visiting Marta in Valencia".into(),
        })
        .await
        .expect("preview memories");
    assert_eq!(preview, vec!["Sister Marta lives in Valencia.".to_owned()]);

    // 4b. Automatic spoken-language lookup under Honcho uses a single bounded `/conclusions/query`
    // call (`list_calls == 0`) instead of listing the entire workspace.
    let lang_sync = honcho.state.messages_uploaded.notified();
    run_chat(
        &alice,
        seed_chat,
        r#"CALL_MEMORY {"action":"store","content":"Speaks English and Italian fluently."}"#,
    )
    .await;
    timeout(Duration::from_secs(3), lang_sync)
        .await
        .expect("language turn synced");
    honcho.state.list_calls.store(0, Ordering::Relaxed);
    let before_queries = honcho.state.query_calls.load(Ordering::Relaxed);
    let speaking = alice
        .call(&GetSpeakingLanguages {})
        .await
        .expect("get speaking languages under Honcho");
    assert_eq!(
        honcho.state.list_calls.load(Ordering::Relaxed),
        0,
        "remembered_languages must not list all workspace conclusions"
    );
    assert_eq!(
        honcho.state.query_calls.load(Ordering::Relaxed),
        before_queries + 1,
        "remembered_languages must issue one bounded query"
    );
    let auto_codes: Vec<&str> = speaking.automatic.iter().map(|c| c.code.as_str()).collect();
    assert!(
        auto_codes.contains(&"eng") && auto_codes.contains(&"ita"),
        "expected eng and ita in automatic speaking languages, got {auto_codes:?}"
    );

    // 5. Turn sync redacts secrets AND chunks messages > 25,000 characters without truncation failure.
    let big_chat = Uuid::new_v4();
    let long_body = format!(
        "Token sk-secret1234567890abcdef1234567890abcdef and notes: {}",
        "word ".repeat(5_500)
    );
    assert!(long_body.chars().count() > 25_000);
    let sync_wait = honcho.state.messages_uploaded.notified();
    run_chat(&alice, big_chat, &long_body).await;
    timeout(Duration::from_secs(3), sync_wait)
        .await
        .expect("chunked turn synced");

    let session_tag = format!("chat-{big_chat}");
    let uploaded: Vec<MockMessage> = honcho
        .workspace_messages(&ws_id)
        .into_iter()
        .filter(|m| m.session_id == session_tag)
        .collect();
    let user_chunks: Vec<&MockMessage> = uploaded.iter().filter(|m| m.peer_id == "user").collect();
    assert!(
        user_chunks.len() >= 2,
        "27k+ char user message must split into >=2 Honcho chunks"
    );
    for chunk in &uploaded {
        assert!(chunk.content.chars().count() <= 25_000);
        assert!(
            !chunk.content.contains("sk-secret1234567890abcdef"),
            "secrets must be redacted before leaving thingy-server"
        );
    }

    // Verify `memory_watermark` advanced in Postgres for compaction coordination.
    let alice_user_id = h
        .app
        .sign_in(&alice_key().public())
        .await
        .unwrap()
        .unwrap()
        .user
        .id()
        .to_owned();
    let session_ref = SessionRef {
        user: alice_user_id,
        id: big_chat,
    };
    timeout(Duration::from_secs(2), async {
        loop {
            if h.app
                .store
                .memory_watermark(&session_ref)
                .await
                .expect("read watermark")
                .is_some()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("sync_turn must advance memory_watermark");

    // 6. Updating `honcho_save_messages = false` at runtime (reusing saved sealed key) disables message uploads.
    let updated = alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: None,
            honcho_workspace_prefix: None,
            honcho_save_messages: Some(false),
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect("disable save_messages");
    assert!(!updated.honcho_save_messages);

    let before_count = honcho.workspace_messages(&ws_id).len();
    let quiet_chat = Uuid::new_v4();
    run_chat(&alice, quiet_chat, "Explicit tool mode only.").await;
    // Give the spawned capture task a turn on the runtime by performing a round-trip RPC.
    let _ = alice.call(&GetMemoryBackend {}).await.unwrap();
    assert_eq!(honcho.workspace_messages(&ws_id).len(), before_count);

    // 7. A Honcho outage (`503`) during over-limit compaction does NOT wedge `memory_watermark` or block compaction.
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: None,
            honcho_workspace_prefix: None,
            honcho_save_messages: Some(true),
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect("re-enable save_messages before outage test");
    // Accumulate two large uncompacted turns while auto-compact is off and Honcho returns 503,
    // leaving `memory_watermark` stuck at turn 1 with unread turns outside KEEP_RECENT_TOKENS.
    alice
        .call(&SetCompactionSettings {
            settings: CompactionSettings {
                enabled: false,
                percent: 50,
                cap_tokens: 10_000_000,
            },
        })
        .await
        .expect("disable auto-compact while seeding uncompacted history");

    honcho.state.fail_status.store(503, Ordering::Relaxed);
    let compact_chat = Uuid::new_v4();
    let filler_turn = format!("Long context segment: {}", "alpha ".repeat(8_000));
    run_chat(&alice, compact_chat, &filler_turn).await;
    let initial_watermark = {
        let alice_uid = h
            .app
            .sign_in(&alice_key().public())
            .await
            .unwrap()
            .unwrap()
            .user
            .id()
            .to_owned();
        h.app
            .store
            .memory_watermark(&SessionRef {
                user: alice_uid,
                id: compact_chat,
            })
            .await
            .expect("read initial watermark")
    };
    run_chat(&alice, compact_chat, &filler_turn).await;

    // Now lower the compaction cap to 8k tokens while Honcho is STILL returning 503:
    // the next turn runs `compact_if_over` -> `catch_up_keeper` -> advances `memory_watermark` -> compacts!
    alice
        .call(&SetCompactionSettings {
            settings: CompactionSettings {
                enabled: true,
                percent: 50,
                cap_tokens: 8_000,
            },
        })
        .await
        .expect("lower compaction cap to 8k tokens");
    run_chat(&alice, compact_chat, "Short follow-up during Honcho 503.").await;

    let alice_uid = h
        .app
        .sign_in(&alice_key().public())
        .await
        .unwrap()
        .unwrap()
        .user
        .id()
        .to_owned();
    let compact_session = SessionRef {
        user: alice_uid,
        id: compact_chat,
    };
    timeout(Duration::from_secs(3), async {
        loop {
            let current_watermark = h
                .app
                .store
                .memory_watermark(&compact_session)
                .await
                .expect("read watermark");
            if let Some(ctx) = h
                .app
                .store
                .session_context(&compact_session)
                .await
                .expect("read session context")
                && current_watermark > initial_watermark
                && ctx
                    .conversation
                    .entries()
                    .iter()
                    .any(|e| e.is_summary() || e.is_native_checkpoint())
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("over-limit session must advance watermark and compact even while Honcho returns 503");
    honcho.state.fail_status.store(0, Ordering::Relaxed);
}

#[tokio::test]
async fn honcho_account_and_scope_isolation_and_member_deletion() {
    let h = Harness::new().await;
    let honcho = MockHoncho::start(&["alice-honcho-1111", "bob-honcho-2222"]).await;
    // Server admin configures the shared server's default `[memory].honcho_base_url`.
    h.app.set_memory_defaults(MemoryDefaultsConfig {
        honcho_base_url: honcho.base_url.clone(),
        ..MemoryDefaultsConfig::default()
    });
    let alice = h.client(alice_key());

    // Owner Alice claims the server on first call, then invites Member Bob.
    let _ = alice.call(&GetMemoryBackend {}).await.unwrap();
    let invite = alice
        .call(&InviteMember { name: "Bob".into() })
        .await
        .expect("invite Bob");
    let bob = h.client(bob_key());
    bob.call(&JoinAccount { code: invite.code })
        .await
        .expect("Bob redeems member invite");

    // SSRF guard: invited member Bob cannot point Honcho at an arbitrary loopback/private URL
    // other than the server admin's configured default Honcho URL.
    let ssrf_err = api_error(
        bob.call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some("http://127.0.0.1:9".into()),
            honcho_workspace_prefix: Some("thingy".into()),
            honcho_save_messages: Some(false),
            honcho_timeout_ms: Some(1_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: Some(SecretText::new("bob-honcho-2222")),
            clear_api_key: false,
        })
        .await
        .expect_err("member SSRF probe to arbitrary loopback port must be rejected"),
    );
    assert!(matches!(ssrf_err, ApiError::BadRequest { .. }));

    // Both Alice and Bob enable Honcho with the SAME workspace prefix ("thingy").
    for (client, key) in [(&alice, "alice-honcho-1111"), (&bob, "bob-honcho-2222")] {
        client
            .call(&SetMemoryBackend {
                backend: MemoryBackendKind::Honcho,
                honcho_base_url: Some(honcho.base_url.clone()),
                honcho_workspace_prefix: Some("thingy".into()),
                honcho_save_messages: Some(false),
                honcho_timeout_ms: Some(3_000),
                honcho_max_cosine_distance: Some(0.65),
                api_key: Some(SecretText::new(key)),
                clear_api_key: false,
            })
            .await
            .expect("enable Honcho");
    }

    // Two distinct workspaces were created on Honcho.
    let workspaces = honcho.workspace_ids();
    assert_eq!(
        workspaces.len(),
        2,
        "each user must own an isolated Honcho workspace"
    );
    assert_ne!(workspaces[0], workspaces[1]);

    // Alice stores memories in User, Project("thingy"), and Account("github") scopes.
    let alice_chat = Uuid::new_v4();
    run_chat(
        &alice,
        alice_chat,
        r#"CALL_MEMORY {"action":"store","content":"Alice personal passport expires in 2031."}"#,
    )
    .await;
    run_chat(
        &alice,
        alice_chat,
        r#"CALL_MEMORY {"action":"store","scope":"project:thingy","content":"Project thingy deploys from main."}"#,
    )
    .await;
    run_chat(
        &alice,
        alice_chat,
        r#"CALL_MEMORY {"action":"store","scope":"account:github","content":"GitHub handle is @alice-dev."}"#,
    )
    .await;

    let alice_scopes = alice.call(&ListMemoryScopes {}).await.unwrap();
    assert_eq!(alice_scopes.len(), 2);
    assert!(alice_scopes.iter().any(|s| {
        s.scope
            == MemoryScope::Project {
                name: "thingy".into(),
            }
    }));
    assert!(alice_scopes.iter().any(|s| {
        s.scope
            == MemoryScope::Account {
                app: "github".into(),
            }
    }));

    // Even if an upstream Honcho server ignored `filters.observed_id`, Rust-side verification drops cross-scope leaks.
    honcho
        .state
        .inject_cross_scope_leak
        .store(true, Ordering::Relaxed);
    let recall_events = run_chat(
        &alice,
        alice_chat,
        r#"CALL_MEMORY {"action":"recall","scope":"project:thingy","query":"passport deploys"}"#,
    )
    .await;
    honcho
        .state
        .inject_cross_scope_leak
        .store(false, Ordering::Relaxed);
    let (tool_ok, tool_out) = memory_tool_result(&recall_events);
    assert!(tool_ok);
    assert!(tool_out.contains("Project thingy deploys from main."));
    assert!(
        !tool_out.contains("passport"),
        "user-scoped conclusion must never leak into project:thingy recall"
    );

    // Unscoped semantic recall lists workspace scope peers and searches each `(peer, peer)` pair.
    let unscoped_events = run_chat(
        &alice,
        alice_chat,
        r#"CALL_MEMORY {"action":"recall","query":"passport deploys handle"}"#,
    )
    .await;
    let (unscoped_ok, unscoped_out) = memory_tool_result(&unscoped_events);
    assert!(
        unscoped_ok,
        "unscoped semantic recall failed: {unscoped_out}"
    );
    assert!(unscoped_out.contains("Alice personal passport expires in 2031."));
    assert!(unscoped_out.contains("Project thingy deploys from main."));
    assert!(unscoped_out.contains("GitHub handle is @alice-dev."));

    // Bob stores memories under prefix "thingy", then switches prefix to "bob_v2" before removal:
    // DeleteMemberData must wipe BOTH workspaces!
    let bob_chat = Uuid::new_v4();
    run_chat(
        &bob,
        bob_chat,
        r#"CALL_MEMORY {"action":"store","content":"Bob bikes to work."}"#,
    )
    .await;
    let bob_memories = bob.call(&ListMemories {}).await.unwrap();
    assert_eq!(bob_memories.len(), 1);
    assert_eq!(bob_memories[0].content, "Bob bikes to work.");

    bob.call(&SetMemoryBackend {
        backend: MemoryBackendKind::Honcho,
        honcho_base_url: None,
        honcho_workspace_prefix: Some("bob_v2".into()),
        honcho_save_messages: Some(false),
        honcho_timeout_ms: None,
        honcho_max_cosine_distance: None,
        api_key: None,
        clear_api_key: false,
    })
    .await
    .expect("Bob changes Honcho workspace prefix");

    let alice_memories = alice.call(&ListMemories {}).await.unwrap();
    assert_eq!(alice_memories.len(), 3);
    assert_eq!(
        alice_memories[0].content, "GitHub handle is @alice-dev.",
        "ListMemories under Honcho must order newest-first (reverse = false)"
    );
    let steal_delete = bob
        .call(&DeleteMemory {
            id: alice_memories[0].id.clone(),
        })
        .await
        .expect_err("Bob cannot delete Alice's conclusion id");
    assert_eq!(api_error(steal_delete), ApiError::NotFound {});
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 3);

    // Admin removes Bob and deletes Bob's member data:
    // - Transient Honcho 503 refuses DeleteMemberData once so Bob's sealed key is retained for retry.
    // - Once Honcho recovers, retrying DeleteMemberData wipes BOTH of Bob's Honcho workspaces.
    let bob_user_id = h
        .app
        .sign_in(&bob_key().public())
        .await
        .unwrap()
        .expect("Bob account")
        .user
        .id()
        .to_owned();
    alice
        .call(&RemoveMember {
            id: bob_user_id.clone(),
        })
        .await
        .expect("remove Bob");

    honcho.state.fail_status.store(503, Ordering::Relaxed);
    let transient_delete_err = api_error(
        alice
            .call(&DeleteMemberData {
                id: bob_user_id.clone(),
            })
            .await
            .expect_err("first transient 503 must not orphan Bob's remote Honcho workspaces"),
    );
    assert!(matches!(transient_delete_err, ApiError::BadRequest { .. }));
    assert!(honcho.state.deleted_workspaces.lock().unwrap().is_empty());

    honcho.state.fail_status.store(0, Ordering::Relaxed);
    alice
        .call(&DeleteMemberData {
            id: bob_user_id.clone(),
        })
        .await
        .expect("retry DeleteMemberData succeeds once Honcho recovers");

    assert_eq!(
        honcho.state.deleted_workspaces.lock().unwrap().len(),
        2,
        "DeleteMemberData must wipe both of Bob's historical Honcho workspaces"
    );
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 3);

    // If a removed member's Honcho endpoint stays permanently down (503 on both attempts),
    // the second explicit DeleteMemberData proceeds with local deletion so the admin is never stuck.
    honcho
        .state
        .valid_keys
        .lock()
        .unwrap()
        .insert("erin-honcho-8888".into());
    let erin_invite = alice
        .call(&InviteMember {
            name: "Erin".into(),
        })
        .await
        .expect("invite Erin");
    let erin_key = SecretKey::from_bytes(&[55; 32]);
    let erin = h.client(erin_key.clone());
    erin.call(&JoinAccount {
        code: erin_invite.code,
    })
    .await
    .expect("Erin redeems member invite");
    erin.call(&SetMemoryBackend {
        backend: MemoryBackendKind::Honcho,
        honcho_base_url: None,
        honcho_workspace_prefix: Some("thingy".into()),
        honcho_save_messages: Some(false),
        honcho_timeout_ms: Some(3_000),
        honcho_max_cosine_distance: Some(0.65),
        api_key: Some(SecretText::new("erin-honcho-8888")),
        clear_api_key: false,
    })
    .await
    .expect("Erin enables Honcho");
    let erin_user_id = h
        .app
        .sign_in(&erin_key.public())
        .await
        .unwrap()
        .expect("Erin account")
        .user
        .id()
        .to_owned();
    alice
        .call(&RemoveMember {
            id: erin_user_id.clone(),
        })
        .await
        .expect("remove Erin");

    honcho.state.fail_status.store(503, Ordering::Relaxed);
    assert!(
        alice
            .call(&DeleteMemberData {
                id: erin_user_id.clone(),
            })
            .await
            .is_err(),
        "first 503 warns admin"
    );
    alice
        .call(&DeleteMemberData {
            id: erin_user_id.clone(),
        })
        .await
        .expect("repeated DeleteMemberData during permanent 503 deletes local member data");
    honcho.state.fail_status.store(0, Ordering::Relaxed);

    // Deleting a chat (`DeleteSession`) deletes its synced Honcho session while preserving
    // explicitly stored standalone facts (`session_id: None`), and `ClearMemories` wipes remaining
    // memories WITHOUT calling `DELETE /workspaces` (avoiding Honcho's 202 async race).
    let deleted_before = honcho.state.deleted_workspaces.lock().unwrap().len();
    alice
        .call(&DeleteSession {
            id: alice_chat.to_string(),
        })
        .await
        .expect("delete Alice chat");
    assert!(
        honcho
            .state
            .deleted_sessions
            .lock()
            .unwrap()
            .iter()
            .any(|(_, sid)| sid == &format!("chat-{alice_chat}")),
        "DeleteSession must delete synced Honcho chat session"
    );
    assert_eq!(
        alice.call(&ListMemories {}).await.unwrap().len(),
        3,
        "explicitly stored facts must survive DeleteSession"
    );

    // Enable message sync in an open chat, clear memories (which soft-deletes the Honcho session
    // `is_active = false`), and continue the SAME open chat immediately: epoch rotation must avoid 404.
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("thingy".into()),
            honcho_save_messages: Some(true),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect("enable message sync for Alice");
    let open_chat = Uuid::new_v4();
    let alice_ws = honcho
        .state
        .workspaces
        .lock()
        .unwrap()
        .iter()
        .find(|(_, ws)| ws.conclusions.len() == 3)
        .map(|(id, _)| id.clone())
        .expect("Alice workspace with 3 conclusions");
    honcho.seed_peer_context(
        &alice_ws,
        "user",
        vec!["Biographical card fact that ClearMemories must wipe."],
        "Old Dreamer representation summary.",
    );
    let uploaded_before = honcho.state.messages_uploaded.notified();
    run_chat(&alice, open_chat, "First message in open chat.").await;
    timeout(Duration::from_secs(2), uploaded_before)
        .await
        .expect("first open_chat turn uploaded");
    assert!(
        h.model
            .last_context
            .lock()
            .unwrap()
            .contains("Biographical card fact that ClearMemories must wipe."),
        "seeded peer_card must appear before ClearMemories"
    );

    let cleared_count = alice.call(&ClearMemories {}).await.expect("clear Honcho");
    assert!(cleared_count >= 3);
    assert_eq!(
        honcho.state.deleted_workspaces.lock().unwrap().len(),
        deleted_before,
        "ClearMemories must not trigger async workspace deletion"
    );

    let uploaded_after = honcho.state.messages_uploaded.notified();
    run_chat(
        &alice,
        open_chat,
        r#"CALL_MEMORY {"action":"store","content":"Stored immediately after ClearMemories."}"#,
    )
    .await;
    timeout(Duration::from_secs(2), uploaded_after)
        .await
        .expect("continuing open_chat after ClearMemories must upload under rotated session epoch");
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 1);

    // Starting a fresh chat after ClearMemories fetches a clean `memory_profile` without the wiped peer card.
    run_chat(&alice, Uuid::new_v4(), "Fresh chat after ClearMemories.").await;
    assert!(
        !h.model
            .last_context
            .lock()
            .unwrap()
            .contains("Biographical card fact that ClearMemories must wipe."),
        "ClearMemories must wipe the Honcho peer card via PUT /peers/user/card"
    );

    // Rebuild Alice's HonchoMemoryProvider (`session_epoch` resets to 0, as after a server restart),
    // switch prefix to `alice_v2` (recording `thingy` in `honcho_targets`), and call `DeleteSession`:
    // both the active workspace AND the historical `thingy` workspace must discover and delete
    // the `-g<epoch>` session via `list_sessions` + `chat_from_session_id`!
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("alice_v2".into()),
            honcho_save_messages: Some(true),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect("Alice switches Honcho prefix to alice_v2");
    alice
        .call(&DeleteSession {
            id: open_chat.to_string(),
        })
        .await
        .expect("delete open_chat across active and historical Honcho workspaces");
    timeout(Duration::from_secs(2), async {
        loop {
            let deleted = honcho.state.deleted_sessions.lock().unwrap().clone();
            let cleaned_epoch_in_historical = deleted.iter().any(|(ws, sid)| {
                ws == &alice_ws && sid.starts_with(&format!("chat-{open_chat}-g"))
            });
            if cleaned_epoch_in_historical {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("DeleteSession while Honcho is active must also delete -g<epoch> sessions in historical honcho_targets");

    // Credential origin isolation: if Alice briefly points at a different Honcho origin with a
    // distinct API key (`foreign-key-0000`), then switches back to `honcho` with `alice-honcho-1111`,
    // subsequent `DeleteSession` calls must NEVER transmit `alice-honcho-1111` to `foreign_honcho`.
    let foreign_honcho = MockHoncho::start(&["foreign-key-0000"]).await;
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(foreign_honcho.base_url.clone()),
            honcho_workspace_prefix: Some("foreign_ws".into()),
            honcho_save_messages: Some(false),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: Some(SecretText::new("foreign-key-0000")),
            clear_api_key: false,
        })
        .await
        .expect("Alice switches to foreign Honcho with foreign key");
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("thingy".into()),
            honcho_save_messages: Some(false),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: Some(SecretText::new("alice-honcho-1111")),
            clear_api_key: false,
        })
        .await
        .expect("Alice switches back to honcho with alice-honcho-1111");
    let after_foreign_chat = Uuid::new_v4();
    run_chat(&alice, after_foreign_chat, "Quick note.").await;
    alice
        .call(&DeleteSession {
            id: after_foreign_chat.to_string(),
        })
        .await
        .expect("delete chat after key rotation across origins");
    tokio::task::yield_now().await;
    assert!(
        !foreign_honcho
            .state
            .seen_tokens
            .lock()
            .unwrap()
            .contains("alice-honcho-1111"),
        "new Honcho API key must never be sent to a historical Honcho target on a different origin"
    );

    // Multi-target member wipe: if Dana previously pointed at `old_honcho` (where her token is later
    // revoked -> 401) and then switched to `honcho` (where her token is still valid), DeleteMemberData
    // tries her CURRENT workspace first and never short-circuits before wiping it, then deletes locally.
    let old_honcho = MockHoncho::start(&["dana-honcho-9999"]).await;
    honcho
        .state
        .valid_keys
        .lock()
        .unwrap()
        .insert("dana-honcho-9999".into());
    let dana_invite = alice
        .call(&InviteMember {
            name: "Dana".into(),
        })
        .await
        .expect("invite Dana");
    let dana = h.client(SecretKey::from_bytes(&[44; 32]));
    dana.call(&JoinAccount {
        code: dana_invite.code,
    })
    .await
    .expect("Dana redeems member invite");
    // Server owner temporarily sets default URL so invited member Dana can configure `old_honcho`,
    // then restores default URL to `honcho` so Dana switches to `honcho` (recording both targets).
    h.app.set_memory_defaults(MemoryDefaultsConfig {
        honcho_base_url: old_honcho.base_url.clone(),
        ..MemoryDefaultsConfig::default()
    });
    dana.call(&SetMemoryBackend {
        backend: MemoryBackendKind::Honcho,
        honcho_base_url: Some(old_honcho.base_url.clone()),
        honcho_workspace_prefix: Some("thingy".into()),
        honcho_save_messages: Some(false),
        honcho_timeout_ms: Some(3_000),
        honcho_max_cosine_distance: Some(0.65),
        api_key: Some(SecretText::new("dana-honcho-9999")),
        clear_api_key: false,
    })
    .await
    .expect("Dana enables old Honcho");
    h.app.set_memory_defaults(MemoryDefaultsConfig {
        honcho_base_url: honcho.base_url.clone(),
        ..MemoryDefaultsConfig::default()
    });
    dana.call(&SetMemoryBackend {
        backend: MemoryBackendKind::Honcho,
        honcho_base_url: Some(honcho.base_url.clone()),
        honcho_workspace_prefix: Some("thingy".into()),
        honcho_save_messages: Some(false),
        honcho_timeout_ms: Some(3_000),
        honcho_max_cosine_distance: Some(0.65),
        api_key: None,
        clear_api_key: false,
    })
    .await
    .expect("Dana switches to active Honcho");
    old_honcho
        .state
        .valid_keys
        .lock()
        .unwrap()
        .remove("dana-honcho-9999");

    let dana_deleted_before = honcho.state.deleted_workspaces.lock().unwrap().len();
    let dana_user_id = h
        .app
        .sign_in(&SecretKey::from_bytes(&[44; 32]).public())
        .await
        .unwrap()
        .expect("Dana account")
        .user
        .id()
        .to_owned();
    alice
        .call(&RemoveMember {
            id: dana_user_id.clone(),
        })
        .await
        .expect("remove Dana");
    alice
        .call(&DeleteMemberData {
            id: dana_user_id.clone(),
        })
        .await
        .expect("DeleteMemberData wipes active Honcho workspace and succeeds locally despite 401 on historical target");
    assert_eq!(
        honcho.state.deleted_workspaces.lock().unwrap().len(),
        dana_deleted_before + 1,
        "Dana's current workspace must still be wiped even when an older recorded target returns 401"
    );
}

#[tokio::test]
async fn memory_export_import_and_cross_backend_migration_preserve_scopes_and_deduplicate() {
    let h = Harness::new().await;
    let honcho = MockHoncho::start(&["alice-honcho-7777"]).await;
    let alice = h.client(alice_key());
    let chat = Uuid::new_v4();

    // 1. Seed scoped memories (plus one future-valid and one already-expired fact) on Native.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","content":"Prefers oat milk in flat whites.","valid_until":"2030-12-31"}"#,
    )
    .await;
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","scope":"project:thingy","content":"Uses cargo nextest for server tests."}"#,
    )
    .await;
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","scope":"account:github","content":"Reviews pull requests daily."}"#,
    )
    .await;
    let ended_two_days_ago = (Utc::now().date_naive() - chrono::Days::new(2))
        .format("%Y-%m-%d")
        .to_string();
    alice
        .call(&ImportMemories {
            memories: vec![ExportedMemory {
                content: "Stayed in Lisbon last week.".into(),
                scope: PortableMemoryScope::User,
                category: String::new(),
                source: "user".into(),
                valid_from: None,
                valid_until: Some(ended_two_days_ago),
                quote: None,
                at: None,
                kind: None,
            }],
        })
        .await
        .expect("seed recently ended fact on Native");

    let native_export = alice.call(&ExportMemories {}).await.expect("export native");
    assert_eq!(native_export.version, 1);
    assert_eq!(native_export.backend, MemoryBackendKind::Native);
    assert_eq!(native_export.memories.len(), 4);
    assert!(native_export.memories.iter().any(|m| {
        m.scope == PortableMemoryScope::User && m.valid_until.as_deref() == Some("2030-12-31")
    }));
    assert!(native_export.memories.iter().any(|m| {
        m.scope
            == PortableMemoryScope::Project {
                name: "thingy".into(),
            }
    }));
    assert!(native_export.memories.iter().any(|m| {
        m.scope
            == PortableMemoryScope::Account {
                app: "github".into(),
            }
    }));

    let expected_active_order: Vec<String> = native_export
        .memories
        .iter()
        .filter(|m| m.content != "Stayed in Lisbon last week.")
        .map(|m| m.content.clone())
        .collect();
    assert_eq!(expected_active_order.len(), 3);

    // 2. Switch to Honcho: active memories start empty, then CopyMemoriesFromBackend copies Native -> Honcho.
    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Honcho,
            honcho_base_url: Some(honcho.base_url.clone()),
            honcho_workspace_prefix: Some("thingy".into()),
            honcho_save_messages: Some(false),
            honcho_timeout_ms: Some(3_000),
            honcho_max_cosine_distance: Some(0.65),
            api_key: Some(SecretText::new("alice-honcho-7777")),
            clear_api_key: false,
        })
        .await
        .expect("switch to Honcho");
    assert!(alice.call(&ListMemories {}).await.unwrap().is_empty());

    let copied_to_honcho = alice
        .call(&CopyMemoriesFromBackend {
            source: MemoryBackendKind::Native,
        })
        .await
        .expect("copy Native -> Honcho");
    assert_eq!(
        copied_to_honcho.imported, 3,
        "expired temporary facts must be skipped when copying to Honcho"
    );
    assert_eq!(copied_to_honcho.skipped_duplicates, 0);
    assert!(
        copied_to_honcho.omitted_metadata >= 2,
        "must count both skipped expired fact and omitted native metadata"
    );
    let mut honcho_listed: Vec<String> = alice
        .call(&ListMemories {})
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.content)
        .collect();
    honcho_listed.sort();
    let mut expected_sorted = expected_active_order.clone();
    expected_sorted.sort();
    assert_eq!(
        honcho_listed, expected_sorted,
        "all 3 active memories must be copied into Honcho without expired facts"
    );

    // Re-running copy deduplicates cleanly.
    let copied_again = alice
        .call(&CopyMemoriesFromBackend {
            source: MemoryBackendKind::Native,
        })
        .await
        .expect("idempotent copy Native -> Honcho");
    assert_eq!(copied_again.imported, 0);
    assert_eq!(copied_again.skipped_duplicates, 3);

    let honcho_scopes = alice.call(&ListMemoryScopes {}).await.unwrap();
    assert_eq!(honcho_scopes.len(), 2);

    // 2b. Bulk ImportMemories of 250 items + 2 spoken-language facts into Honcho:
    // - Uploads the 250 bulk items in 3 batches of <=100 items, preserving inter-batch recency
    //   even though intra-batch conclusions share one transaction timestamp and scrambled NanoIDs.
    // - Separates `"speaks ..."` facts into sequential writes so the newer language preference
    //   always gets a newer Honcho timestamp and wins in `GetSpeakingLanguages`.
    // - Exercises multi-page `/conclusions/list` (>100 items with non-null `next_cursor` on offset pages).
    honcho.state.create_batch_calls.store(0, Ordering::Relaxed);
    let mut bulk_items: Vec<ExportedMemory> = (0..250)
        .map(|i| ExportedMemory {
            content: format!("Bulk imported Honcho memory #{i}."),
            scope: PortableMemoryScope::User,
            category: String::new(),
            source: "user".into(),
            valid_from: None,
            valid_until: None,
            quote: None,
            at: Some(if i < 50 {
                "2026-06-01T12:00:00Z".into()
            } else {
                "2025-01-01T12:00:00Z".into()
            }),
            kind: None,
        })
        .collect();
    bulk_items.push(ExportedMemory {
        content: "Speaks French.".into(),
        scope: PortableMemoryScope::User,
        category: String::new(),
        source: "user".into(),
        valid_from: None,
        valid_until: None,
        quote: None,
        at: Some("2024-01-01T12:00:00Z".into()),
        kind: None,
    });
    bulk_items.push(ExportedMemory {
        content: "Speaks Italian.".into(),
        scope: PortableMemoryScope::User,
        category: String::new(),
        source: "user".into(),
        valid_from: None,
        valid_until: None,
        quote: None,
        at: Some("2026-09-01T12:00:00Z".into()),
        kind: None,
    });
    let bulk_report = alice
        .call(&ImportMemories {
            memories: bulk_items,
        })
        .await
        .expect("bulk import 252 items into Honcho");
    assert_eq!(bulk_report.imported, 252);
    assert_eq!(bulk_report.omitted_metadata, 252);
    assert_eq!(
        honcho.state.create_batch_calls.load(Ordering::Relaxed),
        5,
        "250 bulk items (3 batches) + 2 ordered language facts (2 single writes) = 5 POST /conclusions calls"
    );
    let listed_all = alice.call(&ListMemories {}).await.expect(
        "ListMemories must decode multi-page Honcho offset pages (>100 items with next_cursor)",
    );
    assert_eq!(listed_all.len(), 255);
    assert_eq!(listed_all[0].content, "Speaks Italian.");
    assert_eq!(listed_all[1].content, "Speaks French.");
    for item in &listed_all[2..52] {
        let idx: usize = item
            .content
            .strip_prefix("Bulk imported Honcho memory #")
            .and_then(|s| s.strip_suffix('.'))
            .and_then(|s| s.parse().ok())
            .expect("newest 50 bulk items must come from the 2026-06-01 batch");
        assert!(idx < 50, "expected newest batch item (<50), got #{idx}");
    }
    let langs = alice
        .call(&GetSpeakingLanguages {})
        .await
        .expect("read speaking languages after Honcho import");
    assert_eq!(
        langs.automatic.first().map(|c| c.code.as_str()),
        Some("ita")
    );
    // Clear and re-copy the 3 active Native memories so subsequent assertions see the expected set.
    alice
        .call(&ClearMemories {})
        .await
        .expect("clear bulk Honcho items");
    let recopied = alice
        .call(&CopyMemoriesFromBackend {
            source: MemoryBackendKind::Native,
        })
        .await
        .expect("re-copy Native -> Honcho");
    assert_eq!(recopied.imported, 3);

    // 3. Add a Honcho-born scoped memory, export from Honcho, switch back to Native, and migrate/import.
    run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"store","scope":"project:thingy","content":"Honcho-born note on memory providers."}"#,
    )
    .await;
    let honcho_export = alice.call(&ExportMemories {}).await.expect("export Honcho");
    assert_eq!(honcho_export.backend, MemoryBackendKind::Honcho);
    assert_eq!(honcho_export.memories.len(), 4);

    alice
        .call(&SetMemoryBackend {
            backend: MemoryBackendKind::Native,
            honcho_base_url: None,
            honcho_workspace_prefix: None,
            honcho_save_messages: None,
            honcho_timeout_ms: None,
            honcho_max_cosine_distance: None,
            api_key: None,
            clear_api_key: false,
        })
        .await
        .expect("switch back to Native");

    // Copy Honcho -> Native brings over ONLY the 1 new Honcho-born memory and skips the 3 existing Native ones!
    let copied_to_native = alice
        .call(&CopyMemoriesFromBackend {
            source: MemoryBackendKind::Honcho,
        })
        .await
        .expect("copy Honcho -> Native");
    assert_eq!(copied_to_native.imported, 1);
    assert_eq!(copied_to_native.skipped_duplicates, 3);
    assert_eq!(alice.call(&ListMemories {}).await.unwrap().len(), 5);

    // Portable file import (`ImportMemories`) validates inputs, preserves scopes/dates, and deduplicates.
    let bad_import = alice
        .call(&ImportMemories {
            memories: vec![ExportedMemory {
                content: "   ".into(),
                scope: PortableMemoryScope::User,
                category: String::new(),
                source: "user".into(),
                valid_from: None,
                valid_until: None,
                quote: None,
                at: None,
                kind: None,
            }],
        })
        .await
        .expect_err("empty content must fail validation");
    assert!(matches!(api_error(bad_import), ApiError::BadRequest { .. }));

    alice.call(&ClearMemories {}).await.expect("clear native");
    let long_conclusion = format!(
        "Detailed Honcho Dreamer summary: {}",
        "insight ".repeat(650)
    );
    assert!(long_conclusion.chars().count() > 4_000);
    let mut bundle_with_long = native_export.memories.clone();
    bundle_with_long.push(ExportedMemory {
        content: long_conclusion,
        scope: PortableMemoryScope::User,
        category: String::new(),
        source: "learned".into(),
        valid_from: None,
        valid_until: None,
        quote: None,
        at: None,
        kind: None,
    });
    let imported = alice
        .call(&ImportMemories {
            memories: bundle_with_long,
        })
        .await
        .expect("import JSON bundle (including >4k char Honcho conclusion) into Native");
    assert!(
        imported.imported >= 6,
        "4 native items + >=2 chunks from >4k char item must import cleanly, got {}",
        imported.imported
    );
    assert_eq!(imported.skipped_duplicates, 0);
    assert_eq!(alice.call(&ListMemoryScopes {}).await.unwrap().len(), 2);
}

// ---------------------------------------------------------------------------
// In-process Mock Hindsight 1.4 Server (one bank)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct MockUnit {
    id: Uuid,
    document_id: String,
    text: String,
    tags: Value,
    metadata: Value,
    mentioned_at: Value,
    invalidated: Option<String>,
}

impl MockUnit {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "document_id": self.document_id,
            "fact_type": "world",
            "text": self.text,
            "tags": self.tags,
            "metadata": self.metadata,
            "mentioned_at": self.mentioned_at,
            "invalidated_at": self.invalidated.as_ref().map(|_| "2027-01-02T10:00:00Z"),
            "invalidation_reason": self.invalidated,
        })
    }
}

#[derive(Default)]
struct MockBank {
    exists: bool,
    verbatim_strategy: bool,
    units: Vec<MockUnit>,
}

#[derive(Default)]
struct MockHindsightState {
    bank: Mutex<MockBank>,
    /// Saved memories retained before the bank had the verbatim strategy.
    reworded: AtomicUsize,
    turn_retained: Notify,
}

impl MockHindsightState {
    fn live_texts(&self) -> Vec<String> {
        let bank = self.bank.lock().unwrap();
        let mut texts: Vec<String> = bank
            .units
            .iter()
            .filter(|unit| unit.invalidated.is_none())
            .map(|unit| unit.text.clone())
            .collect();
        texts.sort();
        texts
    }

    fn documents(&self) -> HashSet<String> {
        let bank = self.bank.lock().unwrap();
        bank.units
            .iter()
            .map(|unit| unit.document_id.clone())
            .collect()
    }
}

type Hindsight = State<Arc<MockHindsightState>>;

async fn start_mock_hindsight() -> (String, Arc<MockHindsightState>) {
    let state = Arc::new(MockHindsightState::default());
    let bank = "/v1/default/banks/{bank}";
    let router = Router::new()
        .route(bank, put(hindsight_create).delete(hindsight_delete_bank))
        .route(&format!("{bank}/config"), patch(hindsight_config))
        .route(&format!("{bank}/memories"), post(hindsight_retain))
        .route(&format!("{bank}/memories/list"), get(hindsight_list))
        .route(&format!("{bank}/memories/recall"), post(hindsight_recall))
        .route(
            &format!("{bank}/memories/{{id}}"),
            get(hindsight_unit).patch(hindsight_invalidate),
        )
        .route(&format!("{bank}/documents"), get(hindsight_documents))
        .route(
            &format!("{bank}/documents/{{id}}"),
            delete(hindsight_delete_document),
        )
        .route(&format!("{bank}/reflect"), post(hindsight_reflect))
        .route(&format!("{bank}/mental-models"), post(hindsight_ok))
        .route(
            &format!("{bank}/mental-models/{{id}}/refresh"),
            post(hindsight_ok),
        )
        .route(
            &format!("{bank}/mental-models/{{id}}"),
            get(|| async { StatusCode::NOT_FOUND }),
        )
        .with_state(state.clone())
        .layer(axum::middleware::from_fn(hindsight_auth));

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind mock Hindsight");
    let addr = listener.local_addr().expect("mock Hindsight local_addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    (format!("http://{addr}"), state)
}

const HINDSIGHT_KEY: &str = "hindsight-test-key";

async fn hindsight_auth(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let bearer = format!("Bearer {HINDSIGHT_KEY}");
    match request.headers().get("authorization") {
        Some(value) if value.as_bytes() == bearer.as_bytes() => next.run(request).await,
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn hindsight_ok() -> Json<Value> {
    Json(json!({}))
}

async fn hindsight_create(State(state): Hindsight) -> Json<Value> {
    state.bank.lock().unwrap().exists = true;
    Json(json!({}))
}

async fn hindsight_config(State(state): Hindsight, Json(body): Json<Value>) -> Json<Value> {
    let strategy = &body["updates"]["retain_strategies"]["verbatim_copy"];
    state.bank.lock().unwrap().verbatim_strategy = strategy["retain_extraction_mode"] == "chunks";
    Json(json!({}))
}

async fn hindsight_delete_bank(State(state): Hindsight) -> impl IntoResponse {
    let mut bank = state.bank.lock().unwrap();
    if !bank.exists {
        return StatusCode::NOT_FOUND.into_response();
    }
    *bank = MockBank::default();
    Json(json!({})).into_response()
}

/// A verbatim item is one unit with its text; another is a chat turn, one fact per user line.
async fn hindsight_retain(State(state): Hindsight, Json(body): Json<Value>) -> Json<Value> {
    let mut turn = false;
    {
        let mut bank = state.bank.lock().unwrap();
        bank.exists = true;

        for item in body["items"].as_array().expect("retain items") {
            let document_id = item["document_id"]
                .as_str()
                .expect("document id")
                .to_owned();
            let content = item["content"].as_str().expect("content");
            bank.units.retain(|unit| unit.document_id != document_id);

            let texts = if item["strategy"] == "verbatim_copy" {
                if !bank.verbatim_strategy {
                    state.reworded.fetch_add(1, Ordering::Relaxed);
                }
                vec![content.to_owned()]
            } else {
                turn = true;
                content
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .filter(|line| line["role"] == "user")
                    .filter_map(|line| line["content"].as_str().map(str::to_owned))
                    // The tests' tool calls are orders, not facts.
                    .filter(|text| !text.starts_with("CALL_MEMORY"))
                    .map(|text| format!("Learned: {text}"))
                    .collect()
            };

            for text in texts {
                bank.units.push(MockUnit {
                    id: Uuid::new_v4(),
                    document_id: document_id.clone(),
                    text,
                    tags: item["tags"].clone(),
                    metadata: item["metadata"].clone(),
                    mentioned_at: item["timestamp"].clone(),
                    invalidated: None,
                });
            }
        }
    }
    if turn {
        state.turn_retained.notify_one();
    }
    Json(json!({"success": true}))
}

async fn hindsight_list(
    State(state): Hindsight,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let bank = state.bank.lock().unwrap();
    if !bank.exists {
        return StatusCode::NOT_FOUND.into_response();
    }
    let archived = query
        .get("state")
        .is_some_and(|state| state == "invalidated");
    let offset: usize = query.get("offset").map_or(0, |n| n.parse().unwrap());
    // Fewer than asked, as a server with a lower cap does.
    let limit: usize = query
        .get("limit")
        .map_or(100, |n| n.parse().unwrap())
        .min(2);
    // Every unit of this mock is a `world` fact.
    let items: Vec<Value> = bank
        .units
        .iter()
        .filter(|_| query.get("type").is_none_or(|kind| kind == "world"))
        .filter(|unit| unit.invalidated.is_some() == archived)
        .filter(|unit| {
            query
                .get("document_id")
                .is_none_or(|id| id == &unit.document_id)
        })
        .skip(offset)
        .take(limit)
        .map(MockUnit::json)
        .collect();
    Json(json!({"items": items})).into_response()
}

async fn hindsight_recall(State(state): Hindsight, Json(body): Json<Value>) -> impl IntoResponse {
    let bank = state.bank.lock().unwrap();
    if !bank.exists {
        return StatusCode::NOT_FOUND.into_response();
    }
    let results: Vec<Value> = bank
        .units
        .iter()
        .filter(|unit| unit.invalidated.is_none())
        .filter(|unit| {
            body["tags"].as_array().is_none_or(|tags| {
                tags.iter()
                    .any(|tag| unit.tags.as_array().unwrap().contains(tag))
            })
        })
        .map(MockUnit::json)
        .collect();
    Json(json!({"results": results})).into_response()
}

async fn hindsight_unit(
    State(state): Hindsight,
    Path((_, id)): Path<(String, Uuid)>,
) -> impl IntoResponse {
    let bank = state.bank.lock().unwrap();
    match bank.units.iter().find(|unit| unit.id == id) {
        Some(unit) => Json(unit.json()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn hindsight_invalidate(
    State(state): Hindsight,
    Path((_, id)): Path<(String, Uuid)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let mut bank = state.bank.lock().unwrap();
    let Some(unit) = bank.units.iter_mut().find(|unit| unit.id == id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    unit.invalidated = body["reason"].as_str().map(str::to_owned);
    Json(json!({})).into_response()
}

async fn hindsight_documents(
    State(state): Hindsight,
    Query(query): Query<HashMap<String, String>>,
) -> Json<Value> {
    let tag = json!(query.get("tags"));
    let bank = state.bank.lock().unwrap();
    let ids: BTreeMap<&str, ()> = bank
        .units
        .iter()
        .filter(|unit| unit.tags.as_array().unwrap().contains(&tag))
        .map(|unit| (unit.document_id.as_str(), ()))
        .collect();
    let items: Vec<Value> = ids.keys().map(|id| json!({"id": id})).collect();
    Json(json!({"items": items}))
}

async fn hindsight_delete_document(
    State(state): Hindsight,
    Path((_, id)): Path<(String, String)>,
) -> impl IntoResponse {
    let mut bank = state.bank.lock().unwrap();
    let before = bank.units.len();
    bank.units.retain(|unit| unit.document_id != id);
    if bank.units.len() == before {
        return StatusCode::NOT_FOUND.into_response();
    }
    Json(json!({})).into_response()
}

async fn hindsight_reflect(State(state): Hindsight) -> Json<Value> {
    let count = state.live_texts().len();
    Json(json!({"text": format!("Reflected over {count} memories.")}))
}

fn switch_to(backend: MemoryBackendKind) -> SetMemoryBackend {
    SetMemoryBackend {
        backend,
        honcho_base_url: None,
        honcho_workspace_prefix: None,
        honcho_save_messages: None,
        honcho_timeout_ms: None,
        honcho_max_cosine_distance: None,
        api_key: None,
        clear_api_key: false,
    }
}

async fn hindsight_harness() -> (Harness, Arc<MockHindsightState>) {
    let h = Harness::new().await;
    let (url, state) = start_mock_hindsight().await;
    h.app.set_memory_defaults(MemoryDefaultsConfig {
        hindsight: Some(HindsightServerConfig {
            url,
            api_key: SecretText::new(HINDSIGHT_KEY),
        }),
        ..MemoryDefaultsConfig::default()
    });
    (h, state)
}

async fn texts(client: &Client) -> Vec<String> {
    let mut texts: Vec<String> = client
        .call(&ListMemories {})
        .await
        .expect("list memories")
        .into_iter()
        .map(|memory| memory.content)
        .collect();
    texts.sort();
    texts
}

#[tokio::test]
async fn hindsight_copy_can_be_repeated_resumed_and_reversed_without_duplicates() {
    let (h, hindsight) = hindsight_harness().await;
    let alice = h.client(alice_key());
    let chat = Uuid::new_v4();

    for args in [
        r#"{"action":"store","content":"Prefers oat milk.","valid_until":"2030-12-31"}"#,
        r#"{"action":"store","scope":"project:thingy","content":"Uses cargo nextest."}"#,
        r#"{"action":"store","scope":"account:github","content":"Reviews pull requests daily."}"#,
    ] {
        run_chat(&alice, chat, format!("CALL_MEMORY {args}")).await;
    }
    let native = texts(&alice).await;
    assert_eq!(native.len(), 3);

    let settings = alice
        .call(&switch_to(MemoryBackendKind::Hindsight))
        .await
        .expect("switch to Hindsight");
    assert_eq!(settings.backend, MemoryBackendKind::Hindsight);
    assert!(settings.hindsight_available);

    // One memory is already there, worded with other case and no period, as after a cut copy.
    run_chat(
        &alice,
        Uuid::new_v4(),
        r#"CALL_MEMORY {"action":"store","content":"prefers OAT milk"}"#,
    )
    .await;
    let copy = CopyMemoriesFromBackend {
        source: MemoryBackendKind::Native,
    };
    let first = alice.call(&copy).await.expect("copy to Hindsight");
    assert_eq!((first.imported, first.skipped_duplicates), (2, 1));
    let again = alice.call(&copy).await.expect("copy again");
    assert_eq!((again.imported, again.skipped_duplicates), (0, 3));
    assert_eq!(texts(&alice).await.len(), 3);

    let scopes = alice
        .call(&ExportMemories {})
        .await
        .expect("export Hindsight")
        .memories;
    assert!(scopes.iter().any(|memory| memory.scope
        == PortableMemoryScope::Project {
            name: "thingy".into()
        }));

    alice
        .call(&switch_to(MemoryBackendKind::Native))
        .await
        .expect("switch back");
    let back = alice
        .call(&CopyMemoriesFromBackend {
            source: MemoryBackendKind::Hindsight,
        })
        .await
        .expect("copy back");
    assert_eq!((back.imported, back.skipped_duplicates), (0, 3));
    assert_eq!(texts(&alice).await, native);
    assert_eq!(hindsight.reworded.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn hindsight_memories_change_reflect_and_go_with_their_chats() {
    let (h, hindsight) = hindsight_harness().await;
    let alice = h.client(alice_key());
    alice
        .call(&switch_to(MemoryBackendKind::Hindsight))
        .await
        .expect("switch to Hindsight");

    let chat = Uuid::new_v4();
    let store = r#"CALL_MEMORY {"action":"store","content":"Ana lives in Porto."}"#;
    run_chat(&alice, chat, store).await;
    run_chat(&alice, chat, store).await;
    let saved = alice
        .call(&ListMemories {})
        .await
        .expect("list")
        .into_iter()
        .filter(|memory| memory.content == "Ana lives in Porto.")
        .collect::<Vec<_>>();
    assert_eq!(saved.len(), 1, "storing the same text twice keeps one");

    let events = run_chat(
        &alice,
        chat,
        format!(
            r#"CALL_MEMORY {{"action":"update","id":"{}","content":"Ana lives in Lisbon."}}"#,
            saved[0].id
        ),
    )
    .await;
    let (success, output) = memory_tool_result(&events);
    assert!(success, "{output}");
    let current = alice
        .call(&ListMemories {})
        .await
        .expect("list")
        .into_iter()
        .find(|memory| memory.content == "Ana lives in Lisbon.")
        .expect("the new version is listed");
    assert_ne!(current.id, saved[0].id);
    assert!(output.contains(&current.id), "{output}");
    assert!(
        !texts(&alice)
            .await
            .contains(&"Ana lives in Porto.".to_owned())
    );
    let history = alice
        .call(&ListMemoryHistory {})
        .await
        .expect("Hindsight history");
    assert!(history.iter().any(|version| {
        version.content == "Ana lives in Porto." && version.memory_id == current.id
    }));

    let events = run_chat(
        &alice,
        chat,
        r#"CALL_MEMORY {"action":"reflect","query":"Where does Ana live?"}"#,
    )
    .await;
    let (success, output) = memory_tool_result(&events);
    assert!(success && output.starts_with("Reflected over"), "{output}");

    // Forgetting a saved memory removes it and its earlier version for good.
    alice
        .call(&DeleteMemory {
            id: current.id.clone(),
        })
        .await
        .expect("forget");
    let documents = hindsight.documents();
    assert!(!documents.contains(&current.id) && !documents.contains(&saved[0].id));

    // A fact learned from a chat can only be archived.
    let boat = Uuid::new_v4();
    run_chat(&alice, boat, "I bought a boat.").await;
    timeout(Duration::from_secs(3), async {
        while !hindsight
            .live_texts()
            .contains(&"Learned: I bought a boat.".to_owned())
        {
            hindsight.turn_retained.notified().await;
        }
    })
    .await
    .expect("the turn reaches Hindsight");
    let learned = alice
        .call(&ListMemories {})
        .await
        .expect("list")
        .into_iter()
        .find(|memory| memory.content == "Learned: I bought a boat.")
        .expect("learned fact listed");
    alice
        .call(&DeleteMemory {
            id: learned.id.clone(),
        })
        .await
        .expect("forget learned fact");
    let history = alice.call(&ListMemoryHistory {}).await.expect("history");
    assert!(
        history
            .iter()
            .all(|version| !version.content.contains("boat")),
        "a forgotten fact is not shown again"
    );
    assert!(
        !texts(&alice)
            .await
            .contains(&"Learned: I bought a boat.".to_owned())
    );

    // Deleting the chat reaches Hindsight also while another backend is active.
    alice
        .call(&switch_to(MemoryBackendKind::Native))
        .await
        .expect("switch to native");
    let transcripts = |documents: HashSet<String>| {
        let prefix = format!("t-{}-", boat.simple());
        documents
            .iter()
            .filter(|id| id.starts_with(&prefix))
            .count()
    };
    assert_eq!(transcripts(hindsight.documents()), 1);
    alice
        .call(&DeleteSession {
            id: boat.to_string(),
        })
        .await
        .expect("delete chat");
    assert_eq!(transcripts(hindsight.documents()), 0);

    // Clearing deletes the bank; the next save sets it up again before it writes.
    alice
        .call(&switch_to(MemoryBackendKind::Hindsight))
        .await
        .expect("switch to Hindsight again");
    alice.call(&ClearMemories {}).await.expect("clear");
    assert!(texts(&alice).await.is_empty());
    run_chat(&alice, Uuid::new_v4(), store).await;
    assert!(
        texts(&alice)
            .await
            .contains(&"Ana lives in Porto.".to_owned())
    );
    assert_eq!(hindsight.reworded.load(Ordering::Relaxed), 0);
}
