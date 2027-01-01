use async_trait::async_trait;
use axum::{
    Json, Router,
    body::Bytes,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{Days, Utc};
use flashmind::cron::{CronJob, CronRegistry, JobSchedule};
use flashmind::memory::EmbeddingProvider;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, ContentPart, FinishReason, LlmProvider,
    Provider, Role, StreamEvent, SttRequest, TokenUsage,
};
use futures::StreamExt;
use iroh::{EndpointId, SecretKey};
use serde_json::{Value, json};
use std::{
    ops::Deref,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};
use thingy_server::{
    account::user::User,
    agent::metering::{Charge, Metered, as_agent, billed_to, charged_to},
    agent::models::ModelChoices,
    api::http,
    app::{App, Reach, ServerTools, UserNotice, admin},
    browser::BrowserHost,
    memory::memories::embeddings::{
        Embedder, Embedders, GEMINI_EMBEDDING_2, TEXT_EMBEDDING_3_SMALL,
    },
    protocol::{
        AddHighlight, AddMcpServer, AgentName, ApiError, AppEvent, BotMemoryEdit, BrowserEvent,
        BrowserInput, CancelRun, Chat, ChatLive, CreateBot, CreateCron, DeleteLocation,
        DeletePlace, DeleteTurnsFrom, DeviceKind, DeviceQuery, DistanceTo, Event, ExistingSessions,
        FindPicture, GetAgents, GetCustomInstructions, GetEvents, GetFile, GetKitesurf,
        GetOnePassword, GetRecallSensitivity, GetRun, GetSession, GetSessionAgents,
        GetSessionFiles, GetSessionImages, GetSessionMemories, GetToolOutput, GetUpdates,
        GetUsageBreakdown, Health, Highlight, HistoryEntry, ImprovementStatus, InviteDevice,
        KitesurfState, LinkDevice, ListBots, ListCrons, ListDevices, ListHighlights,
        ListMcpServers, ListMemories, ListMemoryGraph, ListMemoryImprovements, ListPlaces,
        ListSecrets, ListSessions, LiveFrame, LiveSource, MAX_CUSTOM_INSTRUCTIONS_BYTES,
        MeetingHeard, MeetingLine, MeetingName, MemorySource, Mention, MentionKind, MessageBody,
        Notice, PeekInvite, PinSession, PreviewMemories, RecallSensitivity, RefreshOnePassword,
        RemoveDevice, RemoveHighlight, ReorderPinnedSessions, RoutineThread, RunCron, RunEvent,
        SecretText, ServerServiceKey, Session, SetAgents, SetCustomInstructions, SetKitesurf,
        SetOnePassword, SetRecallSensitivity, SetServerKey, SpokenTurns, StartMemoryImprovement,
        SteerRunWith, Steered, SuggestPrompts, TranscribeMeeting, UndoMemoryImprovement, Update,
        UpdateBot, UpdateCron, UpdateLocation, UpdateMemory, UpdatePlace, Upload,
        UpsertPersonProfile, UsageGroup, UsageSubject, WatchBrowser,
        client::{Client, Events, Replies},
        follow::{Follow, OnEvent},
        http as wire,
        link::{LinkOffer, OFFER_TTL, pairing_uri, read_sign_in},
    },
    push::Pulse,
    routines::cron,
    routines::wake::{self, Event as WakeEvent},
    store::{CreateRun, Fact, MemoryKind, NewPlace, Scope, TestDb},
    tools::Transitous,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UnixStream},
    sync::{Notify, mpsc},
    time::timeout,
};
use uuid::Uuid;

/// Alice's key; the server knows her by its public half.
fn alice() -> SecretKey {
    SecretKey::from_bytes(&[1; 32])
}

struct ProviderStub {
    calls: AtomicUsize,
    /// The tools the last chat turn offered the model.
    tools: Mutex<Vec<String>>,
    /// The user messages the last chat turn sent the model.
    asked: Mutex<Vec<String>>,
    /// What came with the user messages of the last chat turn.
    parts: Mutex<Vec<ContentPart>>,
    /// Image parts sent to the vision describer.
    described: Mutex<Vec<ContentPart>>,
    /// The system prompt of the last chat turn.
    system: Mutex<String>,
    /// Everything but the system prompt that the last chat turn started with.
    context: Mutex<String>,
    /// How many sets of suggestions it wrote.
    starters: AtomicUsize,
}

#[async_trait]
impl LlmProvider for ProviderStub {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        // Memory keeping, indexing and chat titles run in the background; they are not counted.
        let system = &request.messages[0].content;

        if system.starts_with("You keep the long-term memory")
            || system.starts_with("You keep the memory")
            || system.contains("Index the supplied facts")
        {
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(r#"{"ops":[]}"#.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        // The ids of the memories listed for tidying or sorting, each with its line.
        let listed: Vec<(String, String)> = request
            .messages
            .iter()
            .filter(|m| m.role == Role::User)
            .flat_map(|m| m.content.lines())
            .filter_map(|line| {
                let (id, _) = line.strip_prefix("- ")?.split_once(" [")?;
                Some((id.to_owned(), line.to_owned()))
            })
            .collect();

        // Forgets all non-user memories unless consolidating a Carla subject cluster.
        if system.starts_with("You consolidate and clean the memories") {
            let automatic = request
                .messages
                .iter()
                .any(|m| m.content.contains("Mode: automatic incremental pass."));
            let done = request.messages.iter().any(|m| m.role == Role::Tool);

            return Box::pin(async_stream::stream! {
                if automatic || done {
                    yield Ok(StreamEvent::ContentDelta("Done.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                    return;
                }

                let mut index = 0usize;
                let mut emit = |name: &str, args: serde_json::Value| {
                    let call_index = index;
                    index += 1;
                    (
                        StreamEvent::ToolCallStart {
                            index: call_index,
                            id: Uuid::new_v4().to_string(),
                            name: name.into(),
                        },
                        StreamEvent::ToolCallDelta {
                            index: call_index,
                            arguments: args.to_string(),
                        },
                    )
                };

                let carla_ids: Vec<String> = listed
                    .iter()
                    .filter(|(_, line)| line.contains("Carla"))
                    .map(|(id, _)| id.clone())
                    .collect();
                let mut handled: std::collections::HashSet<String> =
                    std::collections::HashSet::new();

                if carla_ids.len() >= 2 {
                    for id in &carla_ids {
                        handled.insert(id.clone());
                    }
                    let (start, delta) = emit(
                        "fold_memories",
                        json!({
                            "keep_id": carla_ids[0],
                            "drop_ids": &carla_ids[1..],
                            "content": "Sister Carla lives in Bilbao and works as an architect.",
                            "category": "people",
                            "core": true,
                            "predicate": "lives in",
                            "subject": {
                                "id": -1,
                                "kind": "person",
                                "name": "Carla"
                            },
                            "object": {
                                "id": -2,
                                "kind": "place",
                                "name": "Bilbao"
                            }
                        }),
                    );
                    yield Ok(start);
                    yield Ok(delta);
                }

                let mut prune_ids = Vec::new();
                let mut unchanged_ids = Vec::new();

                for (id, line) in &listed {
                    if handled.contains(id) {
                        continue;
                    }
                    if !line.contains(", user, saved ") {
                        prune_ids.push(id.clone());
                    } else if line.contains(", unfiled, ") {
                        let (start, delta) = emit(
                            "keep_memory",
                            json!({
                                "id": id,
                                "category": "work"
                            }),
                        );
                        yield Ok(start);
                        yield Ok(delta);
                    } else {
                        unchanged_ids.push(id.clone());
                    }
                }

                if !prune_ids.is_empty() {
                    let (start, delta) = emit(
                        "prune_memories",
                        json!({
                            "ids": prune_ids,
                            "reason": "Low-value learned noise"
                        }),
                    );
                    yield Ok(start);
                    yield Ok(delta);
                }

                if !unchanged_ids.is_empty() {
                    let (start, delta) = emit(
                        "keep_unchanged",
                        json!({
                            "ids": unchanged_ids
                        }),
                    );
                    yield Ok(start);
                    yield Ok(delta);
                }

                if index == 0 {
                    yield Ok(StreamEvent::ContentDelta("Done.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                } else {
                    yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                }
            });
        }

        if system.contains("You sort the memories") {
            let done = request.messages.iter().any(|m| m.role == Role::Tool);
            return Box::pin(async_stream::stream! {
                if done {
                    yield Ok(StreamEvent::ContentDelta("Done.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                    return;
                }

                for (index, (id, line)) in listed.into_iter().enumerate() {
                    let arguments = match line.contains("Lisbon") {
                        true => json!({"id": id, "kind": "event", "at": "2025-03-14"}),
                        false => json!({"id": id, "kind": "fact"}),
                    };
                    yield Ok(StreamEvent::ToolCallStart { index, id: Uuid::new_v4().to_string(), name: "sort_memory".into() });
                    yield Ok(StreamEvent::ToolCallDelta { index, arguments: arguments.to_string() });
                }
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            });
        }

        if system.starts_with("You describe images") {
            let parts: Vec<ContentPart> = request
                .messages
                .iter()
                .filter(|m| m.role == Role::User)
                .filter_map(|m| m.parts.clone())
                .flatten()
                .collect();
            self.described.lock().unwrap().extend(parts);
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("A red-over-blue picture.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if system.starts_with("You name chats") {
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Tea preference".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        if system.starts_with("You write conversation starters") {
            let set = self.starters.fetch_add(1, Ordering::SeqCst) + 1;
            return Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(format!("- Tea {set} | Remember I prefer tea\n- Plan {set} | Plan my week")));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            });
        }

        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.tools.lock().unwrap() = request.tools.iter().map(|t| t.name.clone()).collect();
        *self.system.lock().unwrap() = request.messages[0].content.to_string();
        *self.asked.lock().unwrap() = request
            .messages
            .iter()
            .filter(|m| m.role == Role::User)
            .map(|m| m.content.clone())
            .collect();
        *self.parts.lock().unwrap() = request
            .messages
            .iter()
            .filter(|m| m.role == Role::User)
            .filter_map(|m| m.parts.clone())
            .flatten()
            .collect();
        let is_tool_result = request
            .messages
            .last()
            .is_some_and(|m| m.role == Role::Tool);
        if !is_tool_result {
            *self.context.lock().unwrap() = request.messages[1..]
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }

        let (memory_tool, memory) = request
            .messages
            .iter()
            .rfind(|m| m.role == Role::User)
            .and_then(|m| {
                m.content
                    .strip_prefix("Private ")
                    .map(|args| ("bot_memory", args.to_owned()))
                    .or_else(|| {
                        m.content
                            .strip_prefix("Memory ")
                            .map(|args| ("memory", args.to_owned()))
                    })
            })
            .unwrap_or_else(|| {
                (
                    "memory",
                    json!({"action":"store","content":"Prefers tea"}).to_string(),
                )
            });
        // The place a "Find ..." or "Where is ..." message looks for on the map.
        let place = request
            .messages
            .iter()
            .rfind(|m| m.role == Role::User)
            .and_then(|m| {
                let search = m.content.strip_prefix("Find ").map(|name| ("search", name));
                let place = || {
                    m.content
                        .strip_prefix("Where is ")
                        .map(|name| ("place", name))
                };
                let (action, name) = search.or_else(place)?;
                Some(json!({"action": action, "query": name}).to_string())
            });
        // The arguments for `show_route`, as the test writes them.
        let trip = request
            .messages
            .iter()
            .rfind(|m| m.role == Role::User)
            .and_then(|m| m.content.strip_prefix("Draw the trip ").map(str::to_owned));
        // An event the stub finds worth telling the user about.
        let worth_it = request
            .messages
            .iter()
            .any(|m| m.role == Role::User && m.content.starts_with("Worth it."));
        let slow = request
            .messages
            .iter()
            .rfind(|m| m.role == Role::User)
            .is_some_and(|m| m.content == "slow");
        // Opens a page in the browser, then asks the user to sign in there.
        let browsing = request
            .messages
            .iter()
            .rposition(|m| m.role == Role::User && m.content == "Check my orders")
            .and_then(|at| {
                match request.messages[at..]
                    .iter()
                    .filter(|m| m.role == Role::Tool)
                    .count()
                {
                    0 => Some(("browser_open", json!({"url": "https://example.com/login"}))),
                    1 => Some(("browser_sign_in", json!({"site": "Example"}))),
                    _ => None,
                }
            });
        Box::pin(async_stream::stream! {
            if let Some((name, arguments)) = browsing {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name: name.into() });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: arguments.to_string() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            }

            if slow {
                yield Ok(StreamEvent::ContentDelta("Working".into()));
                tokio::time::sleep(Duration::from_secs(60)).await;
            } else if let (false, Some(place)) = (is_tool_result, place) {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name: "open_maps".into() });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: place });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            } else if let (false, Some(trip)) = (is_tool_result, trip) {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name: "show_route".into() });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: trip });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            } else if !is_tool_result && worth_it {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name: "notify_user".into() });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: "{}".into() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            } else if !is_tool_result {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name: memory_tool.into() });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: memory });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            }

            for text in ["I", " remember", " your", " preference", "."] {
                tokio::time::sleep(Duration::from_millis(20)).await;
                yield Ok(StreamEvent::ContentDelta(text.into()));
            }
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
    fn transcribe(&self, _request: SttRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("Remember I prefer tea".into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

struct Harness {
    db: TestDb,
    apps: http::Local,
    /// The server's id, which link offers name.
    server: EndpointId,
    app: Arc<App>,
    provider: Arc<ProviderStub>,
    /// The account alice's key signs into.
    alice_id: String,
}

impl Harness {
    async fn new() -> Self {
        Self::with(ServerTools::default()).await
    }

    async fn with(tools: ServerTools) -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        Self::with_db_and_store(db, store, tools).await
    }

    async fn with_embedders(embedders: Embedders) -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store_with(embedders).await.unwrap();
        Self::with_db_and_store(db, store, ServerTools::default()).await
    }

    async fn with_db_and_store(
        db: TestDb,
        store: thingy_server::store::Store,
        tools: ServerTools,
    ) -> Self {
        let provider = Arc::new(ProviderStub {
            calls: AtomicUsize::new(0),
            tools: Mutex::default(),
            asked: Mutex::default(),
            parts: Mutex::default(),
            described: Mutex::default(),
            system: Mutex::default(),
            context: Mutex::default(),
            starters: AtomicUsize::new(0),
        });
        let app = App::new(
            store,
            provider.clone(),
            AgentLlmConfig::new("openai:test".parse().unwrap()),
            tools,
            ModelChoices::only("openai:test".parse().unwrap()),
        );
        let key = SecretKey::generate();
        let apps = http::Local::start(app.clone(), &key, Pulse::manual())
            .await
            .unwrap();
        let alice_id = app
            .sign_in(&alice().public())
            .await
            .unwrap()
            .expect("a new key is never revoked")
            .user
            .id()
            .to_owned();
        Self {
            db,
            apps,
            server: key.public(),
            app,
            provider,
            alice_id,
        }
    }

    async fn client(&self) -> Client {
        self.client_as(alice()).await
    }

    async fn client_as(&self, identity: SecretKey) -> Client {
        Client::new(self.apps.url(), identity).unwrap()
    }

    /// `identity`'s app following its events stream, which is open on return.
    async fn listen(&self, identity: SecretKey, on_notice: OnNotice) -> Listener {
        let client = Arc::new(self.client_as(identity).await);
        let opened = Arc::new(Notify::new());
        let open = opened.clone();
        let on_event: OnEvent = Arc::new(move |event| match event {
            AppEvent::Notice { notice, .. } => on_notice(*notice),
            // Every stream opens with one.
            AppEvent::Updated { .. } => {
                open.notify_one();
                false
            }
            _ => false,
        });
        let follow = Follow::start(client.clone(), on_event);
        timeout(Duration::from_secs(20), opened.notified())
            .await
            .expect("the events stream opens");
        Listener {
            client,
            _follow: follow,
        }
    }

    /// Sends `notice` to Alice the way a finished run or cron does.
    fn notify(&self, title: &str) {
        let notice = UserNotice {
            user: self.alice_id.clone(),
            notice: Notice {
                title: title.into(),
                body: String::new(),
                session_id: String::new(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        };
        self.app.notifications.send(notice).unwrap();
    }
}

/// Takes a notice; true when the app showed it.
type OnNotice = Arc<dyn Fn(Notice) -> bool + Send + Sync>;

/// An app and the task following its events, dropped together.
struct Listener {
    client: Arc<Client>,
    _follow: Follow,
}

impl Deref for Listener {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

/// Collects the titles of the notices an app takes.
fn inbox() -> (OnNotice, mpsc::UnboundedReceiver<String>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let on_notice: OnNotice = Arc::new(move |notice: Notice| tx.send(notice.title).is_ok());
    (on_notice, rx)
}

async fn next_title(rx: &mut mpsc::UnboundedReceiver<String>) -> String {
    timeout(Duration::from_secs(20), rx.recv())
        .await
        .expect("a notice arrives")
        .expect("the inbox is open")
}

fn api_error(err: anyhow::Error) -> ApiError {
    err.downcast::<ApiError>().unwrap()
}

/// Reads events until the stream ends.
async fn drain(replies: &mut Replies<Event>) -> Vec<RunEvent> {
    let mut events = Vec::new();

    while let Some(event) = replies.next().await.unwrap() {
        events.push(event.event);
    }

    events
}

/// The update id the next `Updated` event names, skipping the others.
async fn next_updated(events: &mut Events) -> i64 {
    loop {
        match events.next().await.unwrap() {
            Some(AppEvent::Updated { last }) => return last,
            Some(_) => {}
            None => panic!("the events stream ended"),
        }
    }
}

/// The run id from a stream's `RunStarted` event.
async fn started(replies: &mut Replies<Event>) -> String {
    match replies.next().await.unwrap().map(|e| e.event) {
        Some(RunEvent::RunStarted { run_id, .. }) => run_id,
        other => panic!("expected RunStarted, got {other:?}"),
    }
}

#[tokio::test]
async fn saved_instructions_reach_the_next_turns_system_prompt() {
    let h = Harness::new().await;
    let c = h.client().await;
    let set = |text: String| SetCustomInstructions { text };

    let saved = c.call(&set("  Call me Sam.\n".into())).await.unwrap();
    assert_eq!(saved, "Call me Sam.");

    let long = "a".repeat(MAX_CUSTOM_INSTRUCTIONS_BYTES + 1);
    let refused = c.call(&set(long)).await.unwrap_err();
    assert!(matches!(api_error(refused), ApiError::BadRequest { .. }));
    assert_eq!(
        c.call(&GetCustomInstructions {}).await.unwrap(),
        "Call me Sam."
    );

    let session_id = Uuid::new_v4();
    let msg = |message: &str| Chat {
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
        bot_id: None,
    };
    let mut replies = c.stream(&msg("Remember I prefer tea")).await.unwrap();
    drain(&mut replies).await;
    let first_system = h.provider.system.lock().unwrap().clone();
    assert!(!first_system.contains("Call me Sam."));
    assert!(first_system.contains("## Markdown and UI shortcuts"));
    assert!(first_system.contains("Item dropdowns (`###`)"));
    assert!(first_system.contains("### build-box-1 · No GPU"));
    assert!(first_system.contains("Paginated sections (`##`)"));
    assert!(first_system.contains("load the `openui` skill"));
    assert!(!first_system.contains("## Reply length"));
    assert!(!first_system.contains("under 60 words"));
    let first_context = h.provider.context.lock().unwrap().clone();
    assert!(
        first_context.contains("\n\nCall me Sam."),
        "{first_context}"
    );
    assert!(
        first_context.contains("tool_search") && !first_context.contains("select:a,b"),
        "{first_context}"
    );

    // Updating or clearing instructions keeps the cached system prompt unchanged.
    c.call(&set("Call me Alex.".into())).await.unwrap();
    drain(&mut c.stream(&msg("Hello again")).await.unwrap()).await;
    assert_eq!(*h.provider.system.lock().unwrap(), first_system);
    assert!(
        h.provider
            .context
            .lock()
            .unwrap()
            .contains("\n\nCall me Alex.")
    );

    c.call(&set(String::new())).await.unwrap();
    drain(&mut c.stream(&msg("One more")).await.unwrap()).await;
    assert_eq!(*h.provider.system.lock().unwrap(), first_system);
    assert!(
        h.provider
            .context
            .lock()
            .unwrap()
            .contains("User instructions: none.")
    );
}

#[tokio::test]
async fn streams_tools_reconnects_idempotency_and_user_isolation() {
    let h = Harness::new().await;
    let c = h.client().await;

    c.call(&Health {}).await.unwrap();

    let session = Uuid::new_v4();
    let chat = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id: session,
        request_id: Uuid::new_v4(),
        message: "Remember I prefer tea".into(),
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
        tool_arguments: true,
        thinking_pick: None,
        model_pick: None,
        bot_id: None,
    };
    let mut replies = c.stream(&chat).await.unwrap();
    let run_id = started(&mut replies).await;
    let evts = drain(&mut replies).await;
    assert!(matches!(evts.last(), Some(RunEvent::RunFinished { .. })));
    assert!(
        evts.iter()
            .any(|e| matches!(e, RunEvent::ToolResult { success: true, .. }))
    );
    // What the call was called with comes before its result.
    let called = evts.windows(2).find_map(|pair| match pair {
        [
            RunEvent::ToolStarted { call_id, .. },
            RunEvent::ToolArguments {
                call_id: of,
                arguments,
            },
        ] if call_id == of => Some(arguments),
        _ => None,
    });
    let called: Value = serde_json::from_str(called.expect("the arguments")).unwrap();
    assert_eq!(called, json!({"action": "store", "content": "Prefers tea"}));
    let text: String = evts
        .iter()
        .filter_map(|e| match e {
            RunEvent::TextDelta { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "I remember your preference.");

    drop(c);
    let c = h.client().await;

    // Resending the request follows the finished run instead of starting another.
    let mut again = c.stream(&chat).await.unwrap();
    assert!(matches!(
        drain(&mut again).await.as_slice(),
        [RunEvent::RunFinished { status, .. }] if status == "completed"
    ));
    let mut resumed = c
        .stream(&GetEvents {
            run_id,
            after: 3,
            progress: false,
            secrets: false,
            choices: false,
            agents: false,
            read_shared: false,
            tool_arguments: false,
        })
        .await
        .unwrap();
    assert!(matches!(
        drain(&mut resumed).await.as_slice(),
        [RunEvent::RunFinished { status, .. }] if status == "completed"
    ));

    let entries = c
        .call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap();
    // One turn: the user message, then the final reply carrying the turn's tool result.
    let [
        HistoryEntry::User { content: asked, .. },
        HistoryEntry::Assistant { content, tools, .. },
    ] = entries.as_slice()
    else {
        panic!("unexpected history: {entries:?}");
    };
    assert_eq!(asked, "Remember I prefer tea");
    assert_eq!(content, "I remember your preference.");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "memory");
    assert!(tools[0].success && !tools[0].call_id.is_empty() && !tools[0].output.is_empty());

    assert_eq!(h.provider.calls.load(Ordering::SeqCst), 2);

    // Another key is not the owner's: it reads nothing.
    let stranger = h.client_as(SecretKey::generate()).await;
    let refused = stranger.call(&ListSessions {}).await.unwrap_err();
    assert!(matches!(api_error(refused), ApiError::Unauthorized {}));
    let sessions = c.call(&ListSessions {}).await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].updated_at > 0);

    // A phone asks which of its cached chats still exist.
    let ids = vec![session.to_string(), Uuid::new_v4().to_string()];
    let existing = ExistingSessions { ids };
    assert_eq!(c.call(&existing).await.unwrap(), [session.to_string()]);
    let refused = stranger.call(&existing).await.unwrap_err();
    assert!(matches!(api_error(refused), ApiError::Unauthorized {}));
    let alice_id = h.alice_id.clone();
    assert_ne!(alice_id, alice().public().to_string());
    assert!(h.app.user(&alice_id).is_some());

    let reopened = h.db.store().await.unwrap();
    assert_eq!(
        User::for_test(reopened.clone(), &alice_id)
            .memory_rows()
            .await
            .unwrap()[0]
            .content,
        "Prefers tea"
    );
    assert!(
        User::for_test(reopened.clone(), &alice_id)
            .session_messages(session)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn cancellation_busy_session_and_invalid_input() {
    let h = Harness::new().await;
    let c = h.client().await;

    let session_id = Uuid::new_v4();
    let slow = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: "slow".into(),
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
        bot_id: None,
    };
    let mut slow_events = c.stream(&slow).await.unwrap();
    let slow_run = started(&mut slow_events).await;

    let busy = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: "again".into(),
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
        bot_id: None,
    };
    let mut busy = c.stream(&busy).await.unwrap();
    assert!(matches!(
        api_error(busy.next().await.unwrap_err()),
        ApiError::Conflict { .. }
    ));

    let empty = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id: Uuid::new_v4(),
        request_id: Uuid::new_v4(),
        message: " ".into(),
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
        bot_id: None,
    };
    let mut empty = c.stream(&empty).await.unwrap();
    assert!(matches!(
        api_error(empty.next().await.unwrap_err()),
        ApiError::BadRequest { .. }
    ));

    let missing = GetRun {
        id: "missing".into(),
    };
    assert_eq!(
        api_error(c.call(&missing).await.unwrap_err()),
        ApiError::NotFound {}
    );
    let mut events = c
        .stream(&GetEvents {
            run_id: "missing".into(),
            after: 0,
            progress: false,
            secrets: false,
            choices: false,
            agents: false,
            read_shared: false,
            tool_arguments: false,
        })
        .await
        .unwrap();
    assert_eq!(
        api_error(events.next().await.unwrap_err()),
        ApiError::NotFound {}
    );

    tokio::time::sleep(Duration::from_millis(200)).await;
    let steer = |images| SteerRunWith {
        mentions: Vec::new(),
        run_id: slow_run.clone(),
        id: Uuid::new_v4(),
        message: String::new(),
        images,
        files: Vec::new(),
    };
    assert!(matches!(
        api_error(c.call(&steer(Vec::new())).await.unwrap_err()),
        ApiError::BadRequest { .. }
    ));
    c.call(&CancelRun {
        id: slow_run.clone(),
    })
    .await
    .unwrap();

    let evts = drain(&mut slow_events).await;
    assert!(
        evts.iter()
            .any(|e| matches!(e, RunEvent::RunFinished { status, .. } if status == "cancelled"))
    );
    // A picture alone is a message: refused only as the run has ended.
    let picture = vec![
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
            .to_owned(),
    ];
    assert!(matches!(
        c.call(&steer(picture)).await.unwrap(),
        Steered::Ended {}
    ));

    h.app.shutdown().await;
}

fn memory_fact(content: &str) -> Fact<'_> {
    Fact {
        content,
        category: None,
        source: MemorySource::User {},
        valid: None,
        origin: None,
        scope: None,
        at: None,
        kind: None,
        refs: Vec::new(),
    }
}

#[tokio::test]
async fn memory_preview_returns_up_to_four_texts_without_starting_a_chat() {
    let h = Harness::new().await;
    let client = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();
    let memories = [
        "Plays chess",
        "Collects stamps",
        "Likes coffee",
        "Grows tulips",
        "Studies physics",
    ];

    for content in memories {
        user.add_memory(memory_fact(content)).await.unwrap();
    }

    let preview = async |draft: &str| {
        client
            .call(&PreviewMemories {
                draft: draft.to_owned(),
            })
            .await
            .unwrap()
    };
    assert!(preview("   ").await.is_empty());
    assert_eq!(
        client.call(&GetRecallSensitivity {}).await.unwrap(),
        RecallSensitivity::Balanced
    );
    assert_eq!(
        api_error(
            client
                .call(&SetRecallSensitivity {
                    sensitivity: RecallSensitivity::Unknown,
                })
                .await
                .unwrap_err()
        ),
        ApiError::BadRequest {
            message: "Pick off, strict, balanced or broad.".to_owned(),
        }
    );
    assert_eq!(preview("chess").await, ["Plays chess"]);
    // A 5-topic dilute query scores 0.316 on the word embedder: skipped under
    // Balanced (keyword floor 0.35), included once switched to Broad (0.22).
    assert!(
        preview("chess stamps coffee tulips physics")
            .await
            .is_empty()
    );
    assert_eq!(
        client
            .call(&SetRecallSensitivity {
                sensitivity: RecallSensitivity::Broad,
            })
            .await
            .unwrap(),
        RecallSensitivity::Broad
    );
    let matches = preview("chess stamps coffee tulips physics").await;
    assert_eq!(matches.len(), 4);
    assert!(matches.iter().all(|text| memories.contains(&text.as_str())));

    assert_eq!(
        client
            .call(&SetRecallSensitivity {
                sensitivity: RecallSensitivity::Off,
            })
            .await
            .unwrap(),
        RecallSensitivity::Off
    );
    assert!(preview("chess").await.is_empty());
    assert!(client.call(&ListSessions {}).await.unwrap().is_empty());

    h.app.shutdown().await;
}

#[tokio::test]
async fn crash_recovery_and_memory_updates_are_durable_and_scoped() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let session = Uuid::new_v4();
    let run = match User::for_test(store.clone(), "alice")
        .create_run(session, "request", "hello")
        .await
        .unwrap()
    {
        CreateRun::Created(run) => run,
        _ => panic!("expected new run"),
    };
    let coffee = User::for_test(store.clone(), "alice")
        .add_memory(memory_fact("coffee"))
        .await
        .unwrap();
    User::for_test(store.clone(), "alice")
        .add_memory(memory_fact("tea"))
        .await
        .unwrap();
    User::for_test(store.clone(), "bob")
        .add_memory(memory_fact("water"))
        .await
        .unwrap();
    assert!(
        !User::for_test(store.clone(), "bob")
            .forget("unknown")
            .await
            .unwrap()
    );
    assert!(
        !User::for_test(store.clone(), "bob")
            .forget(&coffee)
            .await
            .unwrap()
    );
    assert!(
        User::for_test(store.clone(), "alice")
            .forget(&coffee)
            .await
            .unwrap()
    );
    assert_eq!(
        User::for_test(store.clone(), "alice")
            .memory_rows()
            .await
            .unwrap()[0]
            .content,
        "tea"
    );
    assert_eq!(
        User::for_test(store.clone(), "bob")
            .memory_rows()
            .await
            .unwrap()[0]
            .content,
        "water"
    );
    drop(store);
    let store = db.store().await.unwrap();
    store.recover().await.unwrap();
    store.recover().await.unwrap();
    assert_eq!(
        User::for_test(store.clone(), "alice")
            .run(&run.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "interrupted"
    );
    assert!(matches!(
        User::for_test(store.clone(), "alice")
            .create_run(session, "new-request", "hello")
            .await
            .unwrap(),
        CreateRun::Created(_)
    ));
}

/// Runs one `memory` call in a new chat and returns what it said.
async fn memory(c: &Client, arguments: serde_json::Value) -> String {
    memory_in(c, Uuid::new_v4(), arguments).await
}

async fn memory_in(c: &Client, session_id: Uuid, arguments: serde_json::Value) -> String {
    memory_call(c, session_id, None, "Memory", arguments).await
}

async fn memory_call(
    c: &Client,
    session_id: Uuid,
    bot_id: Option<String>,
    prefix: &str,
    arguments: Value,
) -> String {
    let chat = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: format!("{prefix} {arguments}"),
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
    };
    let mut replies = c.stream(&chat).await.unwrap();
    drain(&mut replies)
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::ToolResult { name, output, .. }
                if name == "memory" || name == "bot_memory" =>
            {
                Some(output)
            }
            _ => None,
        })
        .expect("the memory tool runs")
}

fn custom_bot(name: &str) -> CreateBot {
    CreateBot {
        name: name.into(),
        description: String::new(),
        instructions: String::new(),
        avatar_color: None,
        model: None,
        apps: vec![],
        mcp_servers: vec![],
        builtin_tools: vec!["memory".into()],
    }
}

#[tokio::test]
async fn bot_memory_routines_use_only_the_chosen_bots_threads() {
    let h = Harness::new().await;
    let c = h.client().await;
    let bot = c.call(&custom_bot("Planner")).await.unwrap();
    let other = c.call(&custom_bot("Reviewer")).await.unwrap();
    let chat = Uuid::new_v4();
    memory_call(
        &c,
        chat,
        Some(bot.id.clone()),
        "Private",
        json!({"topic":"format","note":"Use lists"}),
    )
    .await;
    let create = |id| CreateCron {
        thread: Some(RoutineThread::Existing { chat }),
        label: "Daily review".into(),
        prompt: "Review plans".into(),
        schedule: "0 8 * * *".into(),
        bot_id: Some(id),
    };
    assert!(c.call(&create(other.id)).await.is_err());
    let id = c.call(&create(bot.id.clone())).await.unwrap();
    let run = RunCron { id: id.clone() };
    assert_eq!(c.call(&run).await.unwrap(), chat.to_string());
    c.call(&UpdateCron {
        id,
        enabled: None,
        label: None,
        schedule: None,
        bot_id: Some(bot.id.clone()),
        clear_bot: false,
        thread: Some(RoutineThread::Fresh),
    })
    .await
    .unwrap();
    let next = c.call(&run).await.unwrap();
    let last = c.call(&run).await.unwrap();
    assert_ne!(next, chat.to_string());
    assert_ne!(next, last);
    let list = c.call(&ListCrons {}).await.unwrap();
    assert!(list[0].fresh_thread);
    assert_eq!(list[0].chat_id.as_ref(), Some(&last));
    assert_eq!(list[0].bot_id, Some(bot.id));
}

#[tokio::test]
async fn bot_memory_is_private_across_threads_and_assistant_memory_is_read_only() {
    let h = Harness::new().await;
    let c = h.client().await;
    let first = c.call(&custom_bot("Planner")).await.unwrap();
    let second = c.call(&custom_bot("Reviewer")).await.unwrap();
    let note = json!({"topic":"format","note":"Use compact timelines"});
    let saved = memory_call(&c, Uuid::new_v4(), Some(first.id.clone()), "Private", note).await;
    assert!(saved.contains("Updated this bot"), "{saved}");

    for bot in [first.id.clone(), second.id.clone()] {
        let own = bot != second.id;
        let result = memory_call(
            &c,
            Uuid::new_v4(),
            Some(bot),
            "Memory",
            json!({"action":"store","content":"global change"}),
        )
        .await;
        assert!(result.contains("not available"), "{result}");
        assert_eq!(
            h.provider
                .context
                .lock()
                .unwrap()
                .contains("Use compact timelines"),
            own
        );
    }
    let saved = c.call(&ListBots {}).await.unwrap().remove(0);
    assert_eq!(saved.memories["format"], "Use compact timelines");
    let edit = |previous, notes| UpdateBot {
        id: first.id.clone(),
        name: None,
        description: None,
        instructions: None,
        avatar_color: None,
        model: None,
        clear_model: false,
        apps: None,
        mcp_servers: None,
        builtin_tools: Some(vec![]),
        enabled: None,
        memory_edit: Some(BotMemoryEdit { previous, notes }),
    };
    let mut notes = saved.memories.clone();
    notes.insert("format".into(), "Use tables".into());
    let change = edit(saved.memories, notes.clone());
    let updated = c.call(&change).await.unwrap();
    assert_eq!(updated.memories, notes);
    assert!(updated.builtin_tools.is_empty());
    assert!(c.call(&change).await.is_err());
    let cleared = c.call(&edit(notes, Default::default())).await.unwrap();
    assert!(cleared.memories.is_empty());

    let saved = memory_call(
        &c,
        Uuid::new_v4(),
        Some(first.id),
        "Private",
        json!({"topic":"format","note":"Use lists"}),
    )
    .await;
    assert!(saved.contains("Updated this bot"), "{saved}");
    assert!(
        !h.provider
            .tools
            .lock()
            .unwrap()
            .iter()
            .any(|name| name == "memory")
    );
    assert!(!h.provider.context.lock().unwrap().contains("Use tables"));
}

#[tokio::test]
async fn reply_memories_follow_the_context_and_explicit_recall() {
    let h = Harness::new().await;
    let client = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();
    let session_id = Uuid::new_v4();
    let request = GetSessionMemories { session_id };
    let chess = user.add_memory(memory_fact("Plays chess")).await.unwrap();
    assert_eq!(
        api_error(client.call(&request).await.unwrap_err()),
        ApiError::NotFound {}
    );

    // A hit from both automatic recall and the tool appears once.
    memory_in(
        &client,
        session_id,
        json!({"action":"recall","query":"Plays chess"}),
    )
    .await;
    assert!(
        h.provider
            .context
            .lock()
            .unwrap()
            .contains("Relevant memory")
    );
    let history = client
        .call(&GetSession {
            id: session_id.to_string(),
            slim: true,
        })
        .await
        .unwrap();
    let HistoryEntry::User { timestamp, .. } = history[0] else {
        panic!("the user opens the turn");
    };
    let turns = client.call(&request).await.unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].message, timestamp);
    assert_eq!(turns[0].memories.len(), 1);
    assert_eq!(turns[0].memories[0].id, chess);
    assert_eq!(turns[0].memories[0].content, "Plays chess");

    // Empty recall lists a new fact that was absent from the prompt.
    let prefix = "é".repeat(160);
    let long = user
        .add_memory(memory_fact(&format!("{prefix} old")))
        .await
        .unwrap();
    let output = memory_in(&client, session_id, json!({"action":"recall"})).await;
    assert!(output.contains(&long));
    assert!(!h.provider.context.lock().unwrap().contains(&prefix));
    let both = client.call(&request).await.unwrap();
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], turns[0]);
    assert_eq!(both[1].memories.len(), 2);
    assert!(both[1].memories.iter().any(|m| m.id == chess));
    let long_ref = both[1]
        .memories
        .iter()
        .find(|m| m.id == long)
        .expect("tool recall recorded long memory");
    assert_eq!(long_ref.content, prefix);

    // A follow-up turn without new automatic hits or recall tool calls keeps
    // earlier memories in prompt context without duplicating them on the new reply.
    memory_in(
        &client,
        session_id,
        json!({"action":"store","content":"Prefers tea"}),
    )
    .await;
    assert!(h.provider.context.lock().unwrap().contains("Plays chess"));
    assert_eq!(client.call(&request).await.unwrap().len(), 2);

    // Edits beyond the snippet also hide the reference.
    client
        .call(&UpdateMemory {
            id: long,
            content: format!("{prefix} new"),
        })
        .await
        .unwrap();
    let edited = client.call(&request).await.unwrap();
    assert_eq!(edited[1].memories, turns[0].memories);
    assert!(user.forget(&chess).await.unwrap());
    assert!(client.call(&request).await.unwrap().is_empty());
    h.app.shutdown().await;
}

/// Deterministic unit vectors in the Gemini 3,072-d space whose cosine against
/// `[1, 0, ...]` equals the `cos=<value>` tag in `text` (defaulting to `0.0`).
struct TaggedGeminiEmbedder;

#[async_trait]
impl EmbeddingProvider for TaggedGeminiEmbedder {
    fn name(&self) -> &str {
        "tagged-gemini"
    }

    fn model(&self) -> &str {
        GEMINI_EMBEDDING_2.id
    }

    fn dimensions(&self) -> usize {
        GEMINI_EMBEDDING_2.dimensions as usize
    }

    async fn embed(&self, text: &str) -> flashmind::memory::Result<Vec<f32>> {
        if let Some(val) = text
            .split_whitespace()
            .find_map(|word| word.strip_prefix("v2p")?.parse::<f32>().ok())
        {
            let cosine = (val / 100.0).clamp(-1.0, 1.0);
            let mut vector = vec![0.0_f32; self.dimensions()];
            vector[2] = cosine;
            vector[3] = (1.0 - cosine * cosine).max(0.0).sqrt();
            return Ok(vector);
        }
        let cosine = text
            .split_whitespace()
            .find_map(|word| word.strip_prefix("cos=")?.parse::<f32>().ok())
            .unwrap_or(0.0)
            .clamp(-1.0, 1.0);
        let mut vector = vec![0.0_f32; self.dimensions()];
        vector[0] = cosine;
        vector[1] = (1.0 - cosine * cosine).max(0.0).sqrt();
        Ok(vector)
    }

    async fn embed_batch(&self, texts: &[&str]) -> flashmind::memory::Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());

        for text in texts {
            out.push(self.embed(text).await?);
        }

        Ok(out)
    }
}

#[tokio::test]
async fn recall_sensitivity_gates_vectors_keywords_and_entity_graph_hops() {
    let embedders = Embedders {
        models: vec![Embedder {
            model: &GEMINI_EMBEDDING_2,
            provider: Arc::new(TaggedGeminiEmbedder),
            pages: None,
            direct: true,
        }],
        default: &GEMINI_EMBEDDING_2,
        legacy: &TEXT_EMBEDDING_3_SMALL,
    };
    let h = Harness::with_embedders(embedders).await;
    let client = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();

    let strong = user
        .add_memory(memory_fact("Strong match cos=0.75"))
        .await
        .unwrap();
    let _balanced_only = user
        .add_memory(memory_fact("Balanced match cos=0.71"))
        .await
        .unwrap();
    let _lane2_balanced = user
        .add_memory(memory_fact("Alpha threshold sample v2p71"))
        .await
        .unwrap();
    let _lane2_broad = user
        .add_memory(memory_fact("Beta threshold check v2p66"))
        .await
        .unwrap();
    // Shares the rare word `zephyr` with the query: 0.55 fails every vector floor,
    // while 0.65 clears Balanced's 0.64 keyword floor without clearing Strict's 0.70.
    let _noisy_keyword = user
        .add_memory(memory_fact("Noisy zephyr collision cos=0.55"))
        .await
        .unwrap();
    let _valid_keyword = user
        .add_memory(memory_fact("Valid zephyr mention cos=0.65"))
        .await
        .unwrap();
    // Graph neighbors of `strong`: `specific_high` shares a 2-memory entity and clears
    // 0.70, `specific_low` shares that entity at 0.60, and `hub_high` is linked only
    // through an entity shared by 26 memories (above the 25-memory hub cap) and ranked
    // behind 6 filler memories so only graph traversal could reach it.
    let specific_high = user
        .add_memory(memory_fact("Specific neighbor above floor cos=0.705"))
        .await
        .unwrap();
    let specific_low = user
        .add_memory(memory_fact("Specific neighbor below floor cos=0.60"))
        .await
        .unwrap();
    for idx in 0..5 {
        user.add_memory(memory_fact(&format!("Filler direct hit {idx} cos=0.74")))
            .await
            .unwrap();
    }
    let hub_only = user
        .add_memory(memory_fact("Hub neighbor behind top six cos=0.702"))
        .await
        .unwrap();
    let mut hub_fillers = Vec::new();

    for idx in 0..25 {
        hub_fillers.push(
            user.add_memory(memory_fact(&format!("Hub background {idx} cos=0.40")))
                .await
                .unwrap(),
        );
    }

    let specific_entity = Uuid::new_v4();
    let hub_entity = Uuid::new_v4();
    let mut conn = h.db.connection().await.unwrap();
    for (id, entities) in [
        (strong.as_str(), vec![specific_entity, hub_entity]),
        (specific_high.as_str(), vec![specific_entity]),
        (specific_low.as_str(), vec![specific_entity]),
        (hub_only.as_str(), vec![hub_entity]),
    ] {
        sqlx::query(
            "INSERT INTO memory_observations (memory_id, scope, entities, model) VALUES ($1, '', $2, $3)
             ON CONFLICT (memory_id) DO UPDATE SET scope = '', entities = EXCLUDED.entities, model = EXCLUDED.model, embedding = NULL",
        )
        .bind(id)
        .bind(&entities)
        .bind(GEMINI_EMBEDDING_2.id)
        .execute(&mut conn)
        .await
        .unwrap();
    }

    for id in &hub_fillers {
        sqlx::query(
            "INSERT INTO memory_observations (memory_id, scope, entities, model) VALUES ($1, '', $2, $3)
             ON CONFLICT (memory_id) DO UPDATE SET scope = '', entities = EXCLUDED.entities, model = EXCLUDED.model, embedding = NULL",
        )
        .bind(id)
        .bind(vec![hub_entity])
        .bind(GEMINI_EMBEDDING_2.id)
        .execute(&mut conn)
        .await
        .unwrap();
    }

    let ask_in = async |sensitivity: RecallSensitivity, query: &str| {
        client
            .call(&SetRecallSensitivity { sensitivity })
            .await
            .unwrap();
        let chat = Uuid::new_v4();
        memory_in(&client, chat, json!({"action":"recall","query": query})).await;
        h.provider.context.lock().unwrap().clone()
    };

    // Balanced (default ~0.70): includes >=0.70 vectors, 0.65 keyword rescue, and
    // specific graph neighbor >=0.70; excludes 0.66 vector, 0.55 keyword, 0.60 graph
    // neighbor, and hub-only graph neighbor.
    let balanced = ask_in(RecallSensitivity::Balanced, "zephyr cos=1.0 ").await;
    assert!(balanced.contains("Strong match cos=0.75"), "{balanced}");
    assert!(
        balanced.contains("Valid zephyr mention cos=0.65"),
        "{balanced}"
    );
    assert!(
        balanced.contains("Specific neighbor above floor cos=0.705"),
        "{balanced}"
    );
    assert!(
        !balanced.contains("Noisy zephyr collision cos=0.55"),
        "{balanced}"
    );
    assert!(
        !balanced.contains("Specific neighbor below floor cos=0.60"),
        "{balanced}"
    );
    assert!(
        !balanced.contains("Hub neighbor behind top six cos=0.702"),
        "{balanced}"
    );
    let balanced_lane2 = ask_in(RecallSensitivity::Balanced, "plainquery v2p100 ").await;
    assert!(
        balanced_lane2.contains("Alpha threshold sample v2p71"),
        "{balanced_lane2}"
    );
    assert!(
        !balanced_lane2.contains("Beta threshold check v2p66"),
        "{balanced_lane2}"
    );

    // Strict (~0.724): keeps 0.75, drops 0.71, 0.65 keyword, and 0.705 graph neighbor.
    let strict = ask_in(RecallSensitivity::Strict, "zephyr cos=1.0 ").await;
    assert!(strict.contains("Strong match cos=0.75"), "{strict}");
    assert!(!strict.contains("Balanced match cos=0.71"), "{strict}");
    assert!(
        !strict.contains("Valid zephyr mention cos=0.65"),
        "{strict}"
    );
    assert!(
        !strict.contains("Specific neighbor above floor cos=0.705"),
        "{strict}"
    );

    // Broad (0.64): includes 0.66 pure vector match, still rejects 0.55 keyword (< 0.58 Recallable).
    let broad_lane2 = ask_in(RecallSensitivity::Broad, "plainquery v2p100 ").await;
    assert!(
        broad_lane2.contains("Beta threshold check v2p66"),
        "{broad_lane2}"
    );
    let broad = ask_in(RecallSensitivity::Broad, "zephyr cos=1.0 ").await;
    assert!(
        !broad.contains("Noisy zephyr collision cos=0.55"),
        "{broad}"
    );

    // Off: no automatic recall at all.
    let off = ask_in(RecallSensitivity::Off, "zephyr cos=1.0 ").await;
    assert!(!off.contains("Relevant memory"), "{off}");

    h.app.shutdown().await;
}

/// Sends `command` to the admin socket at `path` and returns the whole reply.
async fn admin_reply(path: &std::path::Path, command: &str) -> String {
    let mut socket = UnixStream::connect(path).await.unwrap();
    socket
        .write_all(format!("{command}\n").as_bytes())
        .await
        .unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await.unwrap();
    reply
}

#[tokio::test]
async fn past_plans_and_events_are_found_by_when_they_happened() {
    let h = Harness::new().await;
    let c = h.client().await;
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("admin.sock");
    admin::serve(h.app.clone(), socket.clone()).unwrap();
    let alice = &h.alice_id;
    let today = Utc::now().date_naive();
    // Over for longer than an ended fact is kept.
    let visit = (today - Days::new(40)).to_string();
    let met = (today - Days::new(20)).to_string();
    let other = (today - Days::new(30)).to_string();

    memory(&c, json!({"action": "store", "content": "Dentist appointment with Doctor Vidal", "valid_from": visit, "valid_until": visit})).await;
    memory(&c, json!({"action": "store", "content": "Met Ana beside the harbour", "kind": "event", "at": met})).await;
    // Only what the user did not say themselves may be tidied away.
    h.app
        .user(alice)
        .unwrap()
        .add_memory(Fact {
            content: "Collects stamps",
            category: None,
            source: MemorySource::Learned {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();

    // Tidying drops the fact but not what already happened.
    let tidied = admin_reply(&socket, &format!("tidy-memories {alice}")).await;
    assert_eq!(tidied, "tidied memories: 1 changes\n");
    let left = memory(&c, json!({"action": "recall", "query": "collects stamps"})).await;
    assert!(!left.contains("stamps"), "{left}");

    let about = memory(
        &c,
        json!({"action": "recall", "query": "dentist appointment"}),
    )
    .await;
    assert!(
        about.contains("Doctor Vidal") && about.contains("over"),
        "{about}"
    );

    let on =
        async |day: &str| memory(&c, json!({"action": "recall", "from": day, "to": day})).await;
    let then = on(&visit).await;
    assert!(
        then.contains("Doctor Vidal") && !then.contains("harbour"),
        "{then}"
    );
    let then = on(&met).await;
    assert!(
        then.contains("harbour") && !then.contains("Doctor Vidal"),
        "{then}"
    );
    assert_eq!(on(&other).await, "No matching memories.");

    // The event comes up by itself in another chat, and an update keeps what it said.
    let found = memory(
        &c,
        json!({"action": "recall", "query": "Ana beside the harbour"}),
    )
    .await;
    let context = h.provider.context.lock().unwrap().clone();
    assert!(
        context.contains("Relevant memory") && context.contains("Met Ana"),
        "{context}"
    );
    let id = found
        .lines()
        .find(|line| line.contains("harbour"))
        .and_then(|line| line.split(['[', ']']).nth(1))
        .unwrap()
        .to_owned();
    memory(
        &c,
        json!({"action": "update", "id": id, "content": "Met Ana and Luis beside the harbour"}),
    )
    .await;
    let history = memory(&c, json!({"action": "history", "id": id})).await;
    assert!(history.contains("Met Ana beside the harbour"), "{history}");
    assert!(on(&met).await.contains("Luis"));

    h.app.shutdown().await;
}

/// The stub model forgets every learned memory it is shown, so those left are what no pass read.
#[tokio::test]
async fn cleanup_reaches_old_memories_and_reads_past_ten_thousand() {
    let h = Harness::new().await;
    let user = h.app.user(&h.alice_id).unwrap();
    let mut db = h.db.connection().await.unwrap();

    // More of the user's own words than one pass reads, which it may not forget, and a big project.
    for (from, to, scope) in [(1, 210, ""), (211, 10_300, "project:bulk")] {
        sqlx::query(
            "WITH made AS (
                 INSERT INTO memories (id, content, created_at)
                 SELECT gen_random_uuid()::text, 'Filler ' || n, 1000 + n FROM generate_series($1, $2) n
                 RETURNING id
             )
             INSERT INTO memory_meta (memory_id, key, value)
             SELECT id, key, value FROM made, (VALUES ('user', $3), ('source', 'user'), ('kind', 'fact'),
                 ('category', 'work'), ('updated', '2025-01-01 00:00:00'), ('scope', $4)) AS meta (key, value)
             WHERE value <> ''",
        )
        .bind(from)
        .bind(to)
        .bind(&h.alice_id)
        .bind(scope)
        .execute(&mut db)
        .await
        .unwrap();
    }

    // As autovacuum does on a live server; without it the planner guesses at the rows just added.
    sqlx::query("ANALYZE").execute(&mut db).await.unwrap();

    let mut ids = Vec::new();

    for (content, source) in [
        ("Collects rare stamps", MemorySource::Learned {}),
        ("Collects rare stamps and coins", MemorySource::Learned {}),
        ("Lives near the harbour", MemorySource::Learned {}),
        ("Plays chess", MemorySource::Learned {}),
        ("Collects rare stamps from Peru", MemorySource::User {}),
    ] {
        let fact = Fact {
            content,
            category: None,
            source,
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        };
        ids.push(user.add_memory(fact).await.unwrap());
    }

    // All but the last are the oldest there are, and the harbour is in the profile.
    sqlx::query(
        "UPDATE memory_meta SET value = '2020-01-01 00:00:00' WHERE key = 'updated' AND memory_id = ANY($1)",
    )
    .bind(&ids[..4])
    .execute(&mut db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO memory_meta (memory_id, key, value) VALUES ($1, 'core', '1')")
        .bind(&ids[2])
        .execute(&mut db)
        .await
        .unwrap();
    assert_eq!(user.memory_rows().await.unwrap().len(), 10_305);

    let learned = async || {
        let mut left: Vec<String> = user
            .memory_rows()
            .await
            .unwrap()
            .into_iter()
            .filter(|row| row.source == MemorySource::Learned {})
            .map(|row| row.content)
            .collect();
        left.sort();
        left
    };

    // The first pass reads the profile, and the old memories closest to the new one.
    user.compact_scope(&h.app, &Scope::User).await.unwrap();
    assert_eq!(learned().await, ["Plays chess"]);

    // The next one starts with what no pass has read.
    user.compact_scope(&h.app, &Scope::User).await.unwrap();
    assert!(learned().await.is_empty());
}

#[tokio::test]
async fn memory_improvement_consolidates_cards_prunes_clutter_and_undoes() {
    let h = Harness::new().await;
    let c = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();

    let carla_a = user
        .add_memory(Fact {
            content: "Has a sister named Carla",
            category: Some("people"),
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    let carla_b = user
        .add_memory(Fact {
            content: "Carla lives in Bilbao and works as an architect",
            category: Some("people"),
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    let coffee = user
        .add_memory(Fact {
            content: "Prefers dark roast coffee",
            category: Some("preference"),
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    let noise = user
        .add_memory(Fact {
            content: "Checked Tuesday weather forecast",
            category: Some("plan"),
            source: MemorySource::Learned {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();

    let started = c
        .call(&StartMemoryImprovement {
            ids: vec![
                carla_a.clone(),
                carla_b.clone(),
                coffee.clone(),
                noise.clone(),
            ],
            sources: false,
        })
        .await
        .unwrap();

    let finished = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let runs = c.call(&ListMemoryImprovements {}).await.unwrap();
            let run = runs.into_iter().find(|r| r.id == started.id).unwrap();
            if run.status == ImprovementStatus::Completed || run.status == ImprovementStatus::Failed
            {
                break run;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    assert_eq!(
        finished.status,
        ImprovementStatus::Completed,
        "{finished:?}"
    );
    assert_eq!(finished.folded, 1);
    assert_eq!(finished.pruned, 1);
    assert_eq!(finished.relations, 1);
    assert!(finished.can_undo);
    assert!(!finished.undone);

    let after = c.call(&ListMemories {}).await.unwrap();
    let contents: Vec<&str> = after.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(after.len(), 2, "{contents:?}");
    assert!(
        contents.contains(&"Sister Carla lives in Bilbao and works as an architect."),
        "{contents:?}"
    );
    assert!(
        contents.contains(&"Prefers dark roast coffee"),
        "{contents:?}"
    );

    let links = c.call(&ListMemoryGraph {}).await.unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].subject.as_ref().map(|e| e.name.as_str()),
        Some("Carla")
    );

    // Undo restores both the folded fragment and the pruned memory cleanly.
    let undone = c
        .call(&UndoMemoryImprovement { id: finished.id })
        .await
        .unwrap();
    assert!(undone.undone);
    assert!(!undone.can_undo);

    let restored = c.call(&ListMemories {}).await.unwrap();
    let mut restored_texts: Vec<&str> = restored.iter().map(|m| m.content.as_str()).collect();
    restored_texts.sort_unstable();
    assert_eq!(
        restored_texts,
        [
            "Carla lives in Bilbao and works as an architect",
            "Checked Tuesday weather forecast",
            "Has a sister named Carla",
            "Prefers dark roast coffee",
        ]
    );

    // Re-run compaction, manually edit the consolidated card, then undo: user edit stays intact.
    let second = c
        .call(&StartMemoryImprovement {
            ids: vec![carla_a.clone(), carla_b.clone(), noise.clone()],
            sources: false,
        })
        .await
        .unwrap();
    let second_done = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let runs = c.call(&ListMemoryImprovements {}).await.unwrap();
            let run = runs.into_iter().find(|r| r.id == second.id).unwrap();
            if run.status == ImprovementStatus::Completed || run.status == ImprovementStatus::Failed
            {
                break run;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(second_done.status, ImprovementStatus::Completed);

    let kept_card = c
        .call(&ListMemories {})
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.content.contains("Sister Carla"))
        .unwrap();
    c.call(&UpdateMemory {
        id: kept_card.id.clone(),
        content: "Sister Carla lives in Bilbao and runs her own studio.".into(),
    })
    .await
    .unwrap();

    c.call(&UndoMemoryImprovement { id: second_done.id })
        .await
        .unwrap();
    let final_memories = c.call(&ListMemories {}).await.unwrap();
    let final_texts: Vec<&str> = final_memories.iter().map(|m| m.content.as_str()).collect();
    assert!(
        final_texts.contains(&"Sister Carla lives in Bilbao and runs her own studio."),
        "{final_texts:?}"
    );
    assert!(
        final_texts.contains(&"Checked Tuesday weather forecast"),
        "{final_texts:?}"
    );

    h.app.shutdown().await;
}

#[tokio::test]
async fn sorting_dates_older_memories_only_when_applied() {
    let h = Harness::new().await;
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("admin.sock");
    admin::serve(h.app.clone(), socket.clone()).unwrap();
    let user = h.app.user(&h.alice_id).unwrap();

    for content in ["Went to Lisbon on 2025-03-14", "Works at Acme"] {
        user.add_memory(Fact {
            content,
            category: None,
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    }

    let lisbon = async || {
        let rows = user.memory_rows().await.unwrap();
        assert!(
            rows.iter()
                .any(|row| row.content == "Works at Acme" && row.kind == MemoryKind::Fact)
        );
        rows.into_iter()
            .find(|row| row.content.contains("Lisbon"))
            .unwrap()
    };
    let before = lisbon().await;
    let command = format!("sort-memories {}", h.alice_id);

    let reply = admin_reply(&socket, &command).await;
    assert!(reply.contains("dry run: 2 read, 1 changed"), "{reply}");
    assert!(!reply.contains("Lisbon"), "{reply}");
    assert_eq!(lisbon().await.kind, MemoryKind::Fact);

    let reply = admin_reply(&socket, &format!("{command} apply")).await;
    assert!(reply.contains("sorted: 2 read, 1 changed"), "{reply}");
    let after = lisbon().await;
    assert_eq!(after.kind, MemoryKind::Event);
    assert_eq!(after.at.date_naive().to_string(), "2025-03-14");
    assert_eq!((after.id, after.updated_at), (before.id, before.updated_at));

    h.app.shutdown().await;
}

#[tokio::test]
async fn a_woken_agent_reaches_the_phone_only_when_it_asks_to() {
    let h = Harness::new().await;
    let (on_notice, mut titles) = inbox();
    let c = h.listen(alice(), on_notice).await;
    c.call(&Health {}).await.unwrap();
    let user = h.app.user(&h.alice_id).unwrap();
    let event = |description: &str| WakeEvent {
        label: "Arrived in Singapore".into(),
        description: description.into(),
        data: json!({"city": "Singapore"}),
    };
    let finished = |run_id: String| {
        let app = h.app.clone();
        async move {
            timeout(Duration::from_secs(20), async {
                while app.live(&run_id).is_some() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("the run finishes");
        }
    };
    // Change notices carry no title.
    let next_notice = async |titles: &mut mpsc::UnboundedReceiver<String>| loop {
        let title = next_title(titles).await;

        if !title.is_empty() {
            return title;
        }
    };

    // Without notify_user the chat goes away and nothing reaches the phone.
    let quiet = wake::wake(&h.app, &user, event("Not worth it."))
        .await
        .unwrap()
        .expect("a run starts");
    finished(quiet.id).await;
    let sessions = user.sessions().await.unwrap();
    assert!(sessions.iter().all(|s| s.id != quiet.session_id));

    // With it the reply is the notice, in a chat named after the event.
    let told = wake::wake(&h.app, &user, event("Worth it."))
        .await
        .unwrap()
        .expect("a run starts");
    finished(told.id).await;
    assert_eq!(next_notice(&mut titles).await, "Arrived in Singapore");
    let sessions = user.sessions().await.unwrap();
    let session = sessions.iter().find(|s| s.id == told.session_id).unwrap();
    assert_eq!(session.title, "Arrived in Singapore");
}

#[tokio::test]
async fn a_routine_sees_its_chat_and_replies_in_it() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = Uuid::new_v4();
    let mut replies = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: "Remember I prefer tea".into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    drain(&mut replies).await;

    let user = h.app.user(&h.alice_id).unwrap();
    let job = CronJob {
        id: Uuid::new_v4(),
        schedule: JobSchedule::Cron("0 9 * * *".into()),
        task: "Worth it. Remind the user to drink tea.".into(),
        enabled: true,
        once: false,
        metadata: json!({"user_id": h.alice_id, "label": "Tea", "session_id": session.to_string()}),
        created_at: Utc::now(),
        last_run: None,
    };
    let run = cron::run_job(&h.app, &user, &job, cron::Start::Due)
        .await
        .unwrap()
        .expect("a run starts");
    assert_eq!(run.session_id, session.to_string());
    timeout(Duration::from_secs(20), async {
        while h.app.live(&run.id).is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the run finishes");

    // The model saw the chat, then the routine's note.
    assert_eq!(
        *h.provider.asked.lock().unwrap(),
        [
            "Remember I prefer tea",
            "Worth it. Remind the user to drink tea."
        ]
    );
}

/// Waits until run `run_id` is over.
async fn run_over(app: &App, run_id: &str) {
    timeout(Duration::from_secs(20), async {
        while app.live(run_id).is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the run finishes");
}

/// A chat with one turn of the user's in it.
async fn chat_with_a_turn(c: &Client) -> Uuid {
    let session = Uuid::new_v4();
    let mut replies = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: "Remember I prefer tea".into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    drain(&mut replies).await;
    session
}

#[tokio::test]
async fn picks_of_the_at_menu_reach_the_model_and_only_the_users_own() {
    let h = Harness::new().await;
    let c = h.client().await;
    let own = chat_with_a_turn(&c).await.to_string();
    let others = Uuid::new_v4();
    User::for_test(h.db.store().await.unwrap(), "bob")
        .create_run(others, "request", "hello")
        .await
        .unwrap();
    let others = others.to_string();
    let person = c
        .call(&UpsertPersonProfile {
            id: None,
            entity_id: None,
            name: "Ana Example".into(),
            relation: "sister".into(),
            summary: String::new(),
            aliases: Vec::new(),
            facts: vec!["Lives in Lisbon".into()],
            relations: Vec::new(),
        })
        .await
        .unwrap();
    let routine = c
        .call(&CreateCron {
            thread: None,
            label: "Morning summary".into(),
            prompt: "Sum up my mail".into(),
            schedule: "0 8 * * *".into(),
            bot_id: None,
        })
        .await
        .unwrap();
    let mention = |kind, id: &str, name: &str| Mention {
        kind,
        id: id.to_owned(),
        name: name.to_owned(),
    };
    c.call(&SetServerKey {
        service: ServerServiceKey::Kling,
        api_key: Some(SecretText::new("example-kling-token")),
    })
    .await
    .unwrap();
    let session = Uuid::new_v4();
    let text = "Ask @Ana Example about @Trip plan";
    let mut replies = c
        .stream(&Chat {
            mentions: vec![
                mention(MentionKind::Person, &person.id, "Ana Example"),
                mention(MentionKind::App, "gmail", "Gmail"),
                mention(MentionKind::Chat, &own, "Trip plan"),
                mention(MentionKind::Chat, &others, "Secret"),
                mention(MentionKind::Routine, &routine, "Morning summary"),
                mention(MentionKind::Skill, "gone", "Gone"),
                mention(MentionKind::Unknown, "anything", "Anything"),
                mention(
                    MentionKind::Model,
                    "kling:kling-4.5-preview",
                    "Kling 4.5 Preview",
                ),
                mention(MentionKind::Model, "kling:kling-4.0", "Kling 4.0"),
                mention(MentionKind::Model, "fal:fal-ai/veo3.1/lite", "Veo 3.1 Lite"),
            ],
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: text.into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    let events = drain(&mut replies).await;
    assert!(matches!(events.last(), Some(RunEvent::RunFinished { .. })));

    let parts = h.provider.parts.lock().unwrap().clone();
    let note = parts
        .iter()
        .find_map(|part| match part {
            ContentPart::Text { text } if text.contains("picked these by name") => Some(text),
            _ => None,
        })
        .expect("the model reads what was picked");
    for known in ["Lives in Lisbon", "\"Gmail\"", &own, &routine] {
        assert!(note.contains(known), "{known} is missing: {note}");
    }
    assert!(!note.contains(&others), "another user's chat: {note}");
    for known in [
        r#"call video_gen with model "kling:kling-4.5-preview""#,
        r#"call image_gen with model "kling:kling-4.0""#,
        r#"call video_gen with model "kling:kling-4.0""#,
        "There is no key for fal",
    ] {
        assert!(note.contains(known), "{known} is missing: {note}");
    }
    assert!(
        !note.contains(r#"image_gen with model "kling:kling-4.5-preview""#),
        "{note}"
    );
    assert_eq!(note.matches("\n- ").count(), 7, "{note}");

    // The chat shows the message as it was typed, and keeps its mentions on the saved message.
    let history = c
        .call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap();
    assert!(matches!(&history[0], HistoryEntry::User { content, .. } if content == text));

    let page = c
        .call(&GetUpdates {
            after: 0,
            slim: false,
        })
        .await
        .unwrap();
    let user_msg = page
        .updates
        .iter()
        .rev()
        .find_map(|update| match update {
            Update::Message {
                chat_id, message, ..
            } if *chat_id == session
                && matches!(&message.body, MessageBody::User { content, .. } if content == text) =>
            {
                Some(message)
            }
            _ => None,
        })
        .expect("saved user message");
    assert!(
        user_msg
            .mentions
            .iter()
            .any(|m| m.kind == MentionKind::Chat && m.id == own && m.name == "Trip plan")
    );

    // A picture sent in this chat can be picked with `@picture` in a later turn, while one from
    // another chat is ignored.
    let tiny_png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let other_chat = Uuid::new_v4();
    for target_chat in [session, other_chat] {
        let mut pic_turn = c
            .stream(&Chat {
                mentions: Vec::new(),
                browser: false,
                trips: false,
                openui: false,
                session_id: target_chat,
                request_id: Uuid::new_v4(),
                message: "Here is a photo".into(),
                images: vec![tiny_png.into()],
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
                bot_id: None,
            })
            .await
            .unwrap();
        let finished = drain(&mut pic_turn).await;
        assert!(matches!(
            finished.last(),
            Some(RunEvent::RunFinished { .. })
        ));
    }

    let updates = c
        .call(&GetUpdates {
            after: 0,
            slim: false,
        })
        .await
        .unwrap()
        .updates;
    let kept_id = |target_chat: Uuid| -> String {
        updates
            .iter()
            .rev()
            .find_map(|update| match update {
                Update::Message {
                    chat_id, message, ..
                } if *chat_id == target_chat => match &message.body {
                    MessageBody::User { images, .. } if !images.is_empty() => {
                        Some(images[0].id.clone())
                    }
                    _ => None,
                },
                _ => None,
            })
            .expect("saved user picture")
    };
    let own_pic = kept_id(session);
    let foreign_pic = kept_id(other_chat);

    let mut edit_replies = c
        .stream(&Chat {
            mentions: vec![
                mention(MentionKind::Picture, &own_pic, "cabin.png"),
                mention(MentionKind::Picture, &foreign_pic, "other.png"),
            ],
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: "Edit @cabin.png".into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    let edit_events = drain(&mut edit_replies).await;
    assert!(matches!(
        edit_events.last(),
        Some(RunEvent::RunFinished { .. })
    ));

    let pic_parts = h.provider.parts.lock().unwrap().clone();
    let pic_note = pic_parts
        .iter()
        .rev()
        .find_map(|part| match part {
            ContentPart::Text { text } if text.contains("picked these by name") => Some(text),
            _ => None,
        })
        .expect("the model reads the picture mention");
    assert!(
        pic_note.contains(&own_pic),
        "missing own picture: {pic_note}"
    );
    assert!(
        !pic_note.contains(&foreign_pic),
        "leaked another chat's picture: {pic_note}"
    );
}

#[tokio::test]
async fn a_highlight_is_kept_with_its_turn_and_only_for_its_user() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = chat_with_a_turn(&c).await;
    let history = c
        .call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap();
    let [
        HistoryEntry::User { timestamp: at, .. },
        HistoryEntry::Assistant {
            timestamp: reply_at,
            ..
        },
    ] = history.as_slice()
    else {
        panic!("unexpected history: {history:?}");
    };
    let mark = |at: i64, text: &str| AddHighlight {
        id: Uuid::new_v4(),
        session_id: session,
        at,
        start: 2,
        text: text.into(),
        markdown: format!("**{text}**"),
    };

    // A turn the server started has no prompt to name, so the reply's time does too.
    let first = mark(*at, "remember");
    let second = mark(*reply_at, "preference");
    let saved = c.call(&first).await.unwrap();
    assert_eq!(c.call(&first).await.unwrap(), saved);
    c.call(&second).await.unwrap();
    assert_eq!((saved.session_id, saved.at, saved.start), (session, *at, 2));
    assert_eq!(saved.markdown, "**remember**");
    let ids = |list: Vec<Highlight>| list.into_iter().map(|mark| mark.id).collect::<Vec<_>>();
    assert_eq!(
        ids(c.call(&ListHighlights {}).await.unwrap()),
        [second.id, first.id]
    );

    let blank = c.call(&mark(*at, " ")).await.unwrap_err();
    assert!(matches!(api_error(blank), ApiError::BadRequest { .. }));
    let nowhere = c.call(&mark(1, "remember")).await.unwrap_err();
    assert!(matches!(api_error(nowhere), ApiError::NotFound {}));

    let other = User::for_test(h.app.store.clone(), "bob");
    assert!(other.highlights().await.unwrap().is_empty());
    let theirs = mark(*at, "remember");
    assert_eq!(other.add_highlight(&theirs).await.unwrap(), None);
    other.remove_highlight(first.id).await.unwrap();

    c.call(&RemoveHighlight { id: second.id }).await.unwrap();
    assert_eq!(ids(c.call(&ListHighlights {}).await.unwrap()), [first.id]);

    c.call(&DeleteTurnsFrom {
        session_id: session.to_string(),
        timestamp: *at,
    })
    .await
    .unwrap();
    assert!(c.call(&ListHighlights {}).await.unwrap().is_empty());
}

/// A routine of Alice's checking every 15 minutes with `task`, saved, set
/// up from `session` when there is one.
async fn watch(h: &Harness, task: &str, session: Option<Uuid>) -> CronJob {
    let tools = CronRegistry::new(Arc::new(cron::ThingyCronStore::for_user(
        h.app.store.clone(),
        &h.alice_id,
    )));
    let mut metadata = json!({"user_id": h.alice_id, "label": "Sam's reply"});

    if let Some(session) = session {
        metadata["session_id"] = json!(session.to_string());
    }

    tools
        .create_with_metadata(
            JobSchedule::Cron("*/15 * * * *".into()),
            task.into(),
            false,
            metadata,
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_quiet_routine_keeps_its_separator_and_output_without_bumping_the_chat() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = chat_with_a_turn(&c).await;
    let user = h.app.user(&h.alice_id).unwrap();
    let history = async || {
        c.call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap()
    };
    let listed = |sessions: Vec<Session>, id: &str| sessions.into_iter().find(|s| s.id == id);
    let listed_before = listed(user.sessions().await.unwrap(), &session.to_string()).unwrap();

    let job = watch(&h, "Check whether Sam replied.", Some(session)).await;
    let run = cron::run_job(&h.app, &user, &job, cron::Start::Due)
        .await
        .unwrap()
        .expect("a run starts");
    run_over(&h.app, &run.id).await;

    // The run could end itself but not make or change routines.
    let tools = h.provider.tools.lock().unwrap().clone();
    assert!(tools.iter().any(|t| t == "end_routine"), "{tools:?}");
    assert!(!tools.iter().any(|t| t == "cron_create"), "{tools:?}");
    // The chat keeps the routine's separator and output without bumping its position in the list.
    let entries = history().await;
    let [
        HistoryEntry::User { .. },
        HistoryEntry::Assistant { .. },
        HistoryEntry::Scheduled { label, .. },
        HistoryEntry::Assistant { content, .. },
    ] = entries.as_slice()
    else {
        panic!("unexpected history: {entries:?}");
    };
    assert_eq!(label, "Sam's reply");
    assert_eq!(content, "I remember your preference.");
    let listed_after = listed(user.sessions().await.unwrap(), &session.to_string()).unwrap();
    assert_eq!(listed_after.updated_at, listed_before.updated_at);
    // A quiet check goes on running.
    let routines = user.list_crons().await.unwrap();
    assert!(routines.iter().any(|r| r.id == job.id.to_string()));

    // A standalone routine also keeps its run in its chat.
    let loose = watch(&h, "Check whether Sam replied.", None).await;
    let run = cron::run_job(&h.app, &user, &loose, cron::Start::Due)
        .await
        .unwrap()
        .expect("a run starts");
    run_over(&h.app, &run.id).await;
    assert!(listed(user.sessions().await.unwrap(), &run.session_id).is_some());
    let loose_entries = c
        .call(&GetSession {
            id: run.session_id.clone(),
            slim: false,
        })
        .await
        .unwrap();
    assert!(matches!(
        loose_entries.as_slice(),
        [
            HistoryEntry::Scheduled { label, .. },
            HistoryEntry::Assistant { .. },
        ] if label == "Sam's reply"
    ));
}

#[tokio::test]
async fn a_routine_waits_for_its_busy_chat_instead_of_opening_another() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = Uuid::new_v4();
    let mut slow = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: "slow".into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    let slow_run = started(&mut slow).await;
    let user = h.app.user(&h.alice_id).unwrap();
    let job = watch(&h, "Worth it. Tell the user Sam replied.", Some(session)).await;

    // Run now from the app: nothing starts, and no other chat opens.
    let chats = user.sessions().await.unwrap().len();
    let none = cron::run_job(&h.app, &user, &job, cron::Start::Asked)
        .await
        .unwrap();
    assert!(none.is_none());
    assert_eq!(user.sessions().await.unwrap().len(), chats);

    // The scheduler waits for the chat and runs there once it is free.
    let scheduled = {
        let (app, user, job) = (h.app.clone(), user.clone(), job.clone());
        tokio::spawn(async move { cron::run_job(&app, &user, &job, cron::Start::Due).await })
    };
    c.call(&CancelRun { id: slow_run }).await.unwrap();
    let run = timeout(Duration::from_secs(20), scheduled)
        .await
        .expect("the routine starts once the chat is free")
        .unwrap()
        .unwrap()
        .expect("a run starts");
    assert_eq!(run.session_id, session.to_string());
    run_over(&h.app, &run.id).await;
}

/// The app cannot load an image whose site keeps it from others, so it gets a copy.
#[tokio::test]
async fn an_added_server_shows_an_icon_its_site_keeps_from_other_sites() {
    let _ = thingy_proto::https::crypto_provider().install_default();
    let h = Harness::new().await;
    let c = h.client().await;
    let icon = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";
    let copy = format!("data:image/png;base64,{}", STANDARD.encode(icon));

    for (policy, copied) in [("same-site", true), ("cross-origin", false)] {
        let site = mcp_site(icon, policy).await;
        let added = c
            .call(&AddMcpServer {
                name: format!("Pets {policy}"),
                url: format!("{site}/mcp"),
                redirect_uri: None,
                token: None,
            })
            .await
            .unwrap();
        let shown = if copied {
            copy.clone()
        } else {
            format!("{site}/icon.png")
        };
        assert_eq!(added.server.icon_url.as_ref(), Some(&shown));

        let listed = c.call(&ListMcpServers {}).await.unwrap();
        let listed = listed.iter().find(|s| s.id == added.server.id).unwrap();
        assert_eq!(listed.icon_url.as_ref(), Some(&shown));
    }
}

/// A site with an MCP server and an icon served under `policy`.
async fn mcp_site(icon: &'static [u8], policy: &'static str) -> String {
    let answer = |Json(asked): Json<Value>| async move {
        let result = match asked["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": asked["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "pets", "version": "1"},
            }),
            Some("tools/list") => json!({"tools": [
                {"name": "find_pet", "description": "Finds a pet", "inputSchema": {"type": "object"}},
            ]}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        Json(json!({"jsonrpc": "2.0", "id": asked["id"], "result": result})).into_response()
    };
    let picture = move || async move {
        let headers = [
            (header::CONTENT_TYPE, "image/png"),
            (
                header::HeaderName::from_static("cross-origin-resource-policy"),
                policy,
            ),
        ];
        (headers, icon)
    };
    let page = || async { Html(r#"<link rel="icon" href="/icon.png">"#) };
    let routes = Router::new()
        .route("/", get(page))
        .route("/icon.png", get(picture))
        .route("/mcp", post(answer));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes).await });
    base
}

/// A server that refuses every loopback redirect, still starts its sign-in when
/// added: through the app's own link instead.
#[tokio::test]
async fn adding_a_server_that_refuses_loopback_redirects_signs_in_through_the_app_link() {
    let _ = thingy_proto::https::crypto_provider().install_default();
    let h = Harness::new().await;
    let c = h.client().await;
    let redirects = Arc::new(Mutex::new(Vec::new()));
    let site = picky_mcp_site(redirects.clone()).await;

    let added = c
        .call(&AddMcpServer {
            name: "Payroll".into(),
            url: format!("{site}/mcp"),
            redirect_uri: Some("http://127.0.0.1:4567/mcp/callback".into()),
            token: None,
        })
        .await
        .unwrap();

    assert_eq!(
        *redirects.lock().unwrap(),
        [
            "http://127.0.0.1:4567/mcp/callback",
            "http://localhost:4567/mcp/callback",
            "thingy://oauth",
        ]
    );
    let auth_url = added.auth_url.expect("the sign-in starts on its own");
    let redirect = reqwest::Url::parse(&auth_url)
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "redirect_uri")
        .map(|(_, value)| value.into_owned());
    assert_eq!(redirect.as_deref(), Some("thingy://oauth"));
    assert!(!added.server.connected);
}

/// An MCP server that lists its tools to anyone and offers a sign-in whose registration
/// refuses `localhost` and `127.0.0.1` redirects.
async fn picky_mcp_site(redirects: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answer = |Json(asked): Json<Value>| async move {
        let result = match asked["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": asked["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "payroll", "version": "1"},
            }),
            Some("tools/list") => json!({"tools": [
                {"name": "salary", "description": "Works out a salary", "inputSchema": {"type": "object"}},
            ]}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        Json(json!({"jsonrpc": "2.0", "id": asked["id"], "result": result})).into_response()
    };
    let resource = {
        let base = base.clone();
        move || async move {
            Json(json!({"resource": format!("{base}/mcp"), "authorization_servers": [base]}))
        }
    };
    let server = {
        let base = base.clone();
        move || async move {
            Json(json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"),
                "response_types_supported": ["code"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
            }))
        }
    };
    let register = move |Json(asked): Json<Value>| async move {
        let redirect = asked["redirect_uris"][0]
            .as_str()
            .unwrap_or_default()
            .to_owned();

        redirects.lock().unwrap().push(redirect.clone());

        if redirect.starts_with("http://") {
            let refusal = json!({"error": "invalid_redirect_uri", "error_description": "The redirect_uri host is not allowed by this server."});
            return (StatusCode::BAD_REQUEST, Json(refusal)).into_response();
        }

        let client = json!({"client_id": "payroll-client", "redirect_uris": [redirect], "token_endpoint_auth_method": "none"});
        (StatusCode::CREATED, Json(client)).into_response()
    };
    let routes = Router::new()
        .route("/mcp", post(answer))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(resource.clone()),
        )
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .route("/register", post(register));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    base
}

/// A geocoder that knows a shop nearby, one closer by and one in another country.
async fn geocoder() -> Transitous {
    let answer = json!([
        {"name": "Corner Shop", "lat": 41.42, "lon": 2.2, "areas": [{"name": "Exampletown", "default": true}]},
        {"name": "Corner Shop", "lat": 41.401, "lon": 2.2, "street": "Main Street", "houseNumber": "5"},
        {"name": "Corner Shop", "lat": 52.5, "lon": 13.4},
        {"name": "Corner Bakery", "lat": 41.4, "lon": 2.2},
    ]);
    let routes = Router::new().route("/v1/geocode", get(move || async move { Json(answer) }));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes).await });
    Transitous::at(&base).unwrap()
}

/// What `open_maps` returned for `ask`, sent from the phone, and whether it went through.
async fn mapped(c: &Client, ask: &str) -> (String, bool) {
    drawn(c, "open_maps", ask).await
}

/// What `tool` returned for `ask`, from an app that draws trips, and whether it went through.
async fn drawn(c: &Client, tool: &str, ask: &str) -> (String, bool) {
    let mut replies = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: true,
            openui: false,
            session_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            message: ask.into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    drain(&mut replies)
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::ToolResult {
                name,
                output,
                success,
                ..
            } if name == tool => Some((output, success)),
            _ => None,
        })
        .expect("the map was asked for")
}

#[tokio::test]
async fn a_map_shows_places_near_the_phone_or_says_why_not() {
    let h = Harness::with(ServerTools {
        transitous: Some(Arc::new(geocoder().await)),
        ..ServerTools::default()
    })
    .await;
    let c = h.client().await;

    let (why, shown) = mapped(&c, "Find Corner Shop").await;
    assert!(!shown && why.contains("Allow location"), "{why}");

    c.call(&UpdateLocation {
        latitude: 41.4,
        longitude: 2.2,
        accuracy: 10.0,
        timezone: "Europe/Madrid".into(),
        place: None,
    })
    .await
    .unwrap();
    let (output, shown) = mapped(&c, "Find Corner Shop").await;
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(shown);
    assert_eq!(
        output["pins"],
        json!([
            {"label": "Corner Shop", "latitude": 41.401, "longitude": 2.2, "address": "Main Street 5", "distance_m": 111},
            {"label": "Corner Shop", "latitude": 41.42, "longitude": 2.2, "address": "Exampletown", "distance_m": 2224},
        ])
    );
    // Phone apps from before the map read these.
    assert_eq!(output["uri"], "geo:41.4,2.2?q=Corner+Shop");
    assert_eq!(
        output["place"],
        json!({"name": "Corner Shop", "query": "Corner Shop", "mode": "search", "destination": null, "near": {"latitude": 41.4, "longitude": 2.2}})
    );
}

#[tokio::test]
async fn a_map_never_shows_a_place_that_only_looks_like_the_one_asked_for() {
    let h = Harness::with(ServerTools {
        transitous: Some(Arc::new(geocoder().await)),
        ..ServerTools::default()
    })
    .await;
    let c = h.client().await;

    // Another name, and the right name in another town.
    for ask in [
        "Where is The Corner Studio Exampletown",
        "Where is Corner Shop, Othertown",
    ] {
        let (why, shown) = mapped(&c, ask).await;
        assert!(
            !shown && why.contains("closest match was Corner Shop"),
            "{why}"
        );
    }

    let (output, shown) = mapped(&c, "Where is the córner shop, Exampletown").await;
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(shown);
    assert_eq!(
        output["pins"],
        json!([{"label": "Corner Shop", "latitude": 41.42, "longitude": 2.2, "address": "Exampletown"}])
    );
}

#[tokio::test]
async fn a_trip_is_drawn_only_when_every_stop_is_found() {
    let h = Harness::with(ServerTools {
        transitous: Some(Arc::new(geocoder().await)),
        ..ServerTools::default()
    })
    .await;
    let c = h.client().await;
    let offered = || {
        let tools = h.provider.tools.lock().unwrap();
        tools.iter().any(|tool| tool == "show_route")
    };

    // An app that cannot draw a trip has no tool for one.
    chat_with_a_turn(&c).await;
    assert!(!offered());

    let trip = |stops: serde_json::Value, legs: serde_json::Value| {
        format!("Draw the trip {}", json!({"stops": stops, "legs": legs}))
    };
    let start = json!({"name": "Corner Shop, Exampletown", "label": "Exampletown", "code": "EXA"});
    let flight = json!({"mode": "flight", "carrier": "Example Air", "number": "EX 12", "departs": "22:05", "arrives": "06:40", "arrives_days_later": 1});
    let ask = trip(
        json!([start, {"name": "Corner Shop, Main Street 5"}, {"name": "Far Island", "latitude": -17.5, "longitude": -149.5}]),
        json!([{"mode": "train"}, flight]),
    );
    let (output, shown) = drawn(&c, "show_route", &ask).await;
    assert!(shown, "{output}");
    assert!(offered());
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(
        output["stops"],
        json!([
            {"label": "Exampletown", "code": "EXA", "place": "Corner Shop, Exampletown", "latitude": 41.42, "longitude": 2.2},
            {"label": "Corner Shop, Main Street 5", "place": "Corner Shop, Main Street 5", "latitude": 41.401, "longitude": 2.2},
            {"label": "Far Island", "place": "Far Island", "latitude": -17.5, "longitude": -149.5},
        ])
    );
    assert_eq!(output["legs"], json!([{"mode": "train"}, flight]));

    let one = json!([{"mode": "flight"}]);
    for (stops, legs, says) in [
        (
            json!([start, {"name": "Corner Studio"}]),
            &one,
            "closest match was Corner Shop",
        ),
        (json!([start, {"name": "EXB"}]), &one, "is a code"),
        (
            json!([start, {"name": "Far Island", "latitude": 1.0}]),
            &one,
            "or neither",
        ),
        (json!([start]), &one, "give 2 to"),
        (json!([start, start]), &json!([]), "need 1 legs"),
        (
            json!([start, start]),
            &json!([{"mode": "flight", "departs": "9am"}]),
            "is not a time",
        ),
    ] {
        let (why, shown) = drawn(&c, "show_route", &trip(stops, legs.clone())).await;
        assert!(!shown && why.contains(says), "{why}");
    }
}

#[tokio::test]
async fn suggestions_stay_until_one_is_used() {
    let h = Harness::with(ServerTools {
        transitous: Some(Arc::new(geocoder().await)),
        ..ServerTools::default()
    })
    .await;
    let c = h.client().await;
    let first = async || {
        let set = c.call(&SuggestPrompts { refresh: false }).await.unwrap();
        assert!(set.personal);
        set.suggestions[0].title.clone()
    };
    assert_eq!(first().await, "Tea 1");

    // Neither another city nor another message replaces them.
    c.call(&UpdateLocation {
        latitude: 41.4,
        longitude: 2.2,
        accuracy: 10.0,
        timezone: "Europe/Madrid".into(),
        place: None,
    })
    .await
    .unwrap();
    mapped(&c, "Find Corner Shop").await;
    assert_eq!(first().await, "Tea 1");

    // This sends the first suggestion.
    chat_with_a_turn(&c).await;
    assert_eq!(first().await, "Tea 2");
    assert_eq!(first().await, "Tea 2");
}

#[tokio::test]
async fn deleting_the_location_keeps_the_timezone() {
    let h = Harness::new().await;
    let c = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();
    c.call(&UpdateLocation {
        latitude: 41.4,
        longitude: 2.2,
        accuracy: 10.0,
        timezone: "Europe/Madrid".into(),
        place: None,
    })
    .await
    .unwrap();
    assert!(user.get_location().await.unwrap().is_some());

    c.call(&DeleteLocation {}).await.unwrap();
    assert_eq!(user.get_location().await.unwrap(), None);
    assert_eq!(user.get_timezone().await.unwrap(), "Europe/Madrid");
    // Nothing left to delete is not an error.
    c.call(&DeleteLocation {}).await.unwrap();
}

#[tokio::test]
async fn arriving_at_a_place_starts_its_routine_once() {
    let h = Harness::new().await;
    let c = h.client().await;
    let user = h.app.user(&h.alice_id).unwrap();
    let fix = |metres_north: f64, accuracy: f64| UpdateLocation {
        latitude: 41.4 + metres_north / 111_195.0,
        longitude: 2.2,
        accuracy,
        timezone: "Europe/Madrid".into(),
        place: None,
    };
    c.call(&fix(2000.0, 10.0)).await.unwrap();
    let gym = user
        .save_place(&NewPlace {
            name: "Gym",
            latitude: 41.4,
            longitude: 2.2,
            radius: 100,
            address: None,
            inside: false,
        })
        .await
        .unwrap();
    let id = gym.id.to_string();
    c.call(&CreateCron {
        thread: None,
        label: "Log my weights".into(),
        prompt: "Remind me to log weights".into(),
        schedule: format!("arrive:{id}:daily"),
        bot_id: None,
    })
    .await
    .unwrap();
    let places = c.call(&ListPlaces {}).await.unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!((places[0].routines, places[0].here), (1, false));
    let last_run = async || {
        let crons = c.call(&ListCrons {}).await.unwrap();
        crons[0].last_run_at.clone()
    };

    // A blurry fix inside does not count; a sharp one starts the routine.
    c.call(&fix(20.0, 400.0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(last_run().await, None);
    c.call(&fix(20.0, 15.0)).await.unwrap();
    let ran = timeout(Duration::from_secs(20), async {
        loop {
            if let Some(at) = last_run().await {
                return at;
            }

            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the routine starts");
    assert!(c.call(&ListPlaces {}).await.unwrap()[0].here);

    // Jitter at the edge, then leaving and coming back the same day, run nothing more.
    for metres in [110.0, 90.0, 400.0, 10.0] {
        c.call(&fix(metres, 15.0)).await.unwrap();
    }

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(last_run().await, Some(ran));

    let renamed = c
        .call(&UpdatePlace {
            id: id.clone(),
            name: Some("Climbing gym".into()),
            radius: Some(250),
        })
        .await
        .unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.radius),
        ("Climbing gym", 250)
    );
    let too_wide = c
        .call(&UpdatePlace {
            id: id.clone(),
            name: None,
            radius: Some(5000),
        })
        .await;
    assert!(too_wide.is_err());
    c.call(&DeletePlace { id }).await.unwrap();
    assert!(c.call(&ListPlaces {}).await.unwrap().is_empty());
    assert!(c.call(&ListCrons {}).await.unwrap().is_empty());
}

/// The computer Alice links to her account.
fn macbook() -> SecretKey {
    SecretKey::from_bytes(&[7; 32])
}

#[tokio::test]
async fn a_linked_computer_shares_the_account_until_removed() {
    let h = Harness::new().await;
    let server = h.server;
    let (phone_notice, mut phone_titles) = inbox();
    let phone = h.listen(alice(), phone_notice).await;

    let now = SystemTime::now();
    let refused = |offer: LinkOffer| {
        let phone = &phone;
        async move { api_error(phone.call(&LinkDevice { offer }).await.unwrap_err()) }
    };
    let elsewhere = SecretKey::generate().public();
    let wrong_server = LinkOffer::sign(&macbook(), elsewhere, "MacBook", now).unwrap();
    assert!(matches!(
        refused(wrong_server).await,
        ApiError::BadRequest { .. }
    ));
    let old = now - OFFER_TTL - Duration::from_secs(120);
    let expired = LinkOffer::sign(&macbook(), server, "MacBook", old).unwrap();
    assert!(matches!(
        refused(expired).await,
        ApiError::BadRequest { .. }
    ));
    let own_key = LinkOffer::sign(&alice(), server, "Phone", now).unwrap();
    assert!(matches!(refused(own_key).await, ApiError::Conflict { .. }));

    let offer = LinkOffer::sign(&macbook(), server, "MacBook", now).unwrap();
    let linked = phone
        .call(&LinkDevice {
            offer: offer.clone(),
        })
        .await
        .unwrap();
    assert_eq!(linked.kind, DeviceKind::Desktop {});
    assert_eq!(linked.id, macbook().public().to_string());
    assert!(!linked.primary && !linked.this_device);
    assert!(matches!(refused(offer).await, ApiError::Conflict { .. }));

    // The computer signs into Alice's account and takes her notices too.
    let (desk_notice, mut desk_titles) = inbox();
    let desk = h.listen(macbook(), desk_notice).await;
    let devices = desk.call(&ListDevices {}).await.unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices[0].primary && devices[0].id == alice().public().to_string());
    assert!(devices[1].this_device && !devices[1].primary);
    h.notify("Both");
    let mut phone_seen = next_title(&mut phone_titles).await;

    while phone_seen != "Both" {
        phone_seen = next_title(&mut phone_titles).await;
    }

    let mut desk_seen = next_title(&mut desk_titles).await;

    while desk_seen != "Both" {
        desk_seen = next_title(&mut desk_titles).await;
    }

    // Any key links others, not only the account's own.
    let other = LinkOffer::sign(&SecretKey::generate(), server, "Laptop", now).unwrap();
    let laptop = desk.call(&LinkDevice { offer: other }).await.unwrap();
    assert_eq!(laptop.name, "Laptop");
    phone.call(&RemoveDevice { id: laptop.id }).await.unwrap();
    // And shows a code for a new device to join with.
    let invite = desk
        .call(&InviteDevice {
            name: "Desk".into(),
        })
        .await
        .unwrap();
    let joiner = h.client_as(SecretKey::generate()).await;
    let preview = joiner
        .call(&PeekInvite { code: invite.code })
        .await
        .unwrap();
    assert_eq!(preview.name, "Desk");

    // A chat from the computer gets no phone tools.
    let chat = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id: Uuid::new_v4(),
        request_id: Uuid::new_v4(),
        message: "hello from the desk".into(),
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
        bot_id: None,
    };
    let mut replies = desk.stream(&chat).await.unwrap();
    drain(&mut replies).await;
    let tools = h.provider.tools.lock().unwrap().clone();
    assert!(tools.iter().any(|name| name == "memory"));
    assert!(!tools.iter().any(|name| name == "set_alarm"));
    let sessions = phone.call(&ListSessions {}).await.unwrap();
    assert!(sessions.iter().any(|s| s.id == chat.session_id.to_string()));

    phone.call(&RemoveDevice { id: linked.id }).await.unwrap();
    assert_eq!(phone.call(&ListDevices {}).await.unwrap().len(), 1);
    assert!(desk.call(&Health {}).await.is_err());
}

#[tokio::test]
async fn a_client_follows_its_log_and_fetches_only_what_is_new() {
    let h = Harness::new().await;
    let c = h.client().await;
    let mut newest = c.events(None).await.unwrap();
    let start = next_updated(&mut newest).await;
    let empty = c
        .call(&GetUpdates {
            after: start,
            slim: false,
        })
        .await
        .unwrap();
    assert!(empty.updates.is_empty() && !empty.more);

    let session = Uuid::new_v4();
    let mut replies = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: "Remember I prefer tea".into(),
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
            bot_id: None,
        })
        .await
        .unwrap();
    drain(&mut replies).await;

    // Each time the stream says the log moved, the client asks for what it
    // lacks, until the reply is saved.
    let replied = |updates: &[Update]| {
        updates.iter().any(|update| {
            matches!(update, Update::Message { message, .. }
                if matches!(message.body, MessageBody::Assistant { .. }))
        })
    };
    let page = loop {
        let page = c
            .call(&GetUpdates {
                after: start,
                slim: false,
            })
            .await
            .unwrap();

        if replied(&page.updates) {
            break page;
        }

        timeout(Duration::from_secs(10), next_updated(&mut newest))
            .await
            .expect("the log moves");
    };
    let last = page.last;
    let Some(Update::Chat { chat, .. }) = page.updates.first() else {
        panic!("no chat first: {page:?}");
    };
    assert_eq!(chat.id, session);
    let texts: Vec<&str> = page
        .updates
        .iter()
        .filter_map(|update| match update {
            Update::Message {
                message, chat_id, ..
            } if *chat_id == session => match &message.body {
                MessageBody::User { content, .. } | MessageBody::Assistant { content } => {
                    Some(content.as_str())
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        ["Remember I prefer tea", "I remember your preference."]
    );
    assert!(
        c.call(&GetUpdates {
            after: last,
            slim: false
        })
        .await
        .unwrap()
        .updates
        .is_empty()
    );

    // Older apps still read the same chat the old way.
    let history = c
        .call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap();
    assert!(
        matches!(history.first(), Some(HistoryEntry::User { content, .. }) if content == "Remember I prefer tea")
    );
}

/// The tool calls of a slim sync of all `c`'s chats, each with its message's id.
async fn slim_steps(c: &Client) -> Vec<(i64, MessageBody)> {
    let sync = GetUpdates {
        after: 0,
        slim: true,
    };
    let page = c.call(&sync).await.unwrap();
    page.updates
        .into_iter()
        .filter_map(|update| match update {
            Update::Message { message, .. } => Some((message.id, message.body)),
            _ => None,
        })
        .filter(|(_, body)| {
            matches!(
                body,
                MessageBody::Tool { .. } | MessageBody::ToolStep { .. }
            )
        })
        .collect()
}

#[tokio::test]
async fn a_slim_sync_leaves_out_outputs_the_chat_does_not_draw() {
    let h = Harness::new().await;
    let c = h.client().await;
    let long = "tea ".repeat(500);
    let store = json!({"action": "store", "content": long, "password": "hunter2"});
    drawn(&c, "memory", &format!("Memory {store}")).await;
    let stops = json!([
        {"name": "Far Island", "latitude": -17.5, "longitude": -149.5},
        {"name": "Near Island", "latitude": -16.5, "longitude": -151.5},
    ]);
    let trip = json!({"stops": stops, "legs": [{"mode": "ferry"}]});
    drawn(&c, "show_route", &format!("Draw the trip {trip}")).await;

    // The turns are saved after their streams end.
    let steps = timeout(Duration::from_secs(4), async {
        loop {
            let steps = slim_steps(&c).await;

            if steps.len() == 2 {
                return steps;
            }

            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both calls are saved");

    let mut memory = None;
    for (id, body) in steps {
        let MessageBody::ToolStep {
            name,
            label,
            arguments,
            output,
            ..
        } = body
        else {
            panic!("a whole call in a slim sync: {body:?}");
        };
        assert!(!label.is_empty());

        if name == "show_route" {
            assert!(output.unwrap().contains("Far Island"));
        } else {
            assert_eq!(output, None);
            assert!(!arguments.contains("hunter2"));
            let arguments: serde_json::Value = serde_json::from_str(&arguments).unwrap();
            let content = arguments["content"].as_str().unwrap();
            assert!(long.starts_with(content) && content.len() < 400);
            memory = Some(id);
        }
    }
    let message_id = memory.expect("the memory call");

    // An app from before slim syncs still gets every output.
    let old = GetUpdates {
        after: 0,
        slim: false,
    };
    let whole = c.call(&old).await.unwrap().updates;
    let kept = whole.iter().find_map(|update| match update {
        Update::Message { message, .. } if message.id == message_id => match &message.body {
            MessageBody::Tool { output, .. } => Some(output.clone()),
            _ => None,
        },
        _ => None,
    });
    let loaded = c.call(&GetToolOutput { message_id }).await.unwrap().output;
    assert!(!loaded.is_empty());
    assert_eq!(kept, Some(loaded));

    // Recalling returns the whole memory each time, which only the old sync carries.
    let recall = json!({"action": "recall", "query": "tea"});
    for _ in 0..3 {
        drawn(&c, "memory", &format!("Memory {recall}")).await;
    }
    timeout(Duration::from_secs(4), async {
        while slim_steps(&c).await.len() < 5 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the recalls are saved");
    let slim = GetUpdates {
        after: 0,
        slim: true,
    };
    let whole = wire::encode(&c.call(&old).await.unwrap()).unwrap().len();
    let slim = wire::encode(&c.call(&slim).await.unwrap()).unwrap().len();
    println!("sync bytes: whole {whole}, slim {slim}");
    assert!(slim < whole, "whole {whole}, slim {slim}");

    let bob = User::for_test(h.app.store.clone(), "bob");
    assert_eq!(bob.tool_output(message_id).await.unwrap(), None);
    let missing = GetToolOutput {
        message_id: i64::MAX,
    };
    assert!(matches!(
        c.call(&missing)
            .await
            .unwrap_err()
            .downcast_ref::<ApiError>(),
        Some(ApiError::NotFound {})
    ));
}

/// An ElevenLabs that hears one person on the microphone and two on the call, whose first words the
/// microphone picks up from the speakers.
async fn scribe() -> String {
    let word = |text: &str, start: f64, speaker: &str| json!({"type": "word", "text": text, "start": start, "end": start + 0.3, "speaker_id": speaker});
    let space = json!({"type": "spacing", "text": " "});
    let mine = json!({"text": "", "words": [
        word("needs", 0.6, "speaker_0"), space, word("an", 1.0, "speaker_0"), space, word("answer.", 1.4, "speaker_0"),
        word("I", 4.0, "speaker_0"), space, word("can", 4.3, "speaker_0"), space, word("call", 4.6, "speaker_0"), space, word("them.", 4.9, "speaker_0"),
    ]});
    let theirs = json!({"text": "", "speaker_names": {"speaker_1": "Ana"}, "words": [
        word("Venue", 0.1, "speaker_0"), space, word("needs", 0.5, "speaker_0"), space, word("an", 0.9, "speaker_0"), space, word("answer.", 1.3, "speaker_0"),
        word("By", 2.2, "speaker_1"), space, word("Thursday.", 2.5, "speaker_1"),
        word("Good.", 6.0, "speaker_0"),
    ]});
    let hear = move |headers: HeaderMap, body: Bytes| async move {
        assert_eq!(headers["xi-api-key"], "test-key");
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("scribe_v3") && body.contains("recording.m4a"));
        Json(if body.contains("THE-CALL") {
            theirs
        } else {
            mine
        })
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes = Router::new().route("/v1/speech-to-text", post(hear));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    base
}

#[tokio::test]
async fn a_meeting_comes_back_as_who_said_what_without_the_echo_of_the_call() {
    let mut tools = ServerTools {
        elevenlabs_key: Some("test-key".to_owned().into()),
        ..ServerTools::default()
    };
    tools.voice.elevenlabs_url = scribe().await;
    let h = Harness::with(tools).await;
    let c = h.client().await;
    let ask = TranscribeMeeting {
        mine_bytes: 13,
        mime: "audio/mp4".into(),
    };
    let (mut up, mut replies) = c.duplex(&ask).await.unwrap();

    // The files' ends do not fall on the frames'.
    for piece in ["MY-MICRO", "PHONETHE", "-CALL"] {
        up.send(&serde_bytes::ByteBuf::from(piece.as_bytes()))
            .await
            .unwrap();
    }
    up.finish().unwrap();

    let line = |speaker, start_ms, text: &str| MeetingLine {
        speaker,
        start_ms,
        text: text.into(),
    };
    assert_eq!(
        replies.next().await.unwrap(),
        Some(MeetingHeard::Done {
            lines: vec![
                line(1, 100, "Venue needs an answer."),
                line(2, 2200, "By Thursday."),
                line(0, 4000, "I can call them."),
                line(1, 6000, "Good."),
            ],
            names: vec![MeetingName {
                speaker: 2,
                name: "Ana".into(),
            }],
        })
    );

    // A recording that stopped going up half way is not half a meeting.
    let (up, mut replies) = c.duplex(&ask).await.unwrap();
    let mut up = up;
    up.finish().unwrap();
    assert!(matches!(
        api_error(replies.next().await.unwrap_err()),
        ApiError::BadRequest { .. }
    ));

    // Without an ElevenLabs key it goes through OpenRouter, whose words come without spaces.
    let heard = json!({"text": "", "words": [
        {"word": "Hello", "start": 0.2, "end": 0.5, "speaker": 0},
        {"word": "all.", "start": 0.6, "end": 0.9, "speaker": 0},
        {"word": "Hi!", "start": 1.0, "end": 1.2, "speaker": 1},
    ]});
    let hear = move |headers: HeaderMap, body: Bytes| async move {
        assert_eq!(headers["authorization"], "Bearer router-key");
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("elevenlabs/scribe-v3") && body.contains("verbose_json"));
        Json(heard)
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut tools = ServerTools {
        openrouter_key: Some("router-key".to_owned().into()),
        ..ServerTools::default()
    };
    tools.voice.openrouter_url = format!("http://{}", listener.local_addr().unwrap());
    let routes = Router::new().route("/api/v1/audio/transcriptions", post(hear));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let routed = Harness::with(tools).await;
    let ask = TranscribeMeeting {
        mine_bytes: 0,
        ..ask
    };
    let (mut up, mut replies) = routed.client().await.duplex(&ask).await.unwrap();
    up.send(&serde_bytes::ByteBuf::from(b"THE-CALL".as_slice()))
        .await
        .unwrap();
    up.finish().unwrap();
    assert_eq!(
        replies.next().await.unwrap(),
        Some(MeetingHeard::Done {
            lines: vec![line(1, 200, "Hello all."), line(2, 1000, "Hi!")],
            names: Vec::new(),
        })
    );

    // A server with no key says so.
    let bare = Harness::new().await;
    let (mut up, mut replies) = bare.client().await.duplex(&ask).await.unwrap();
    let _ = up.finish();
    assert_eq!(
        replies.next().await.unwrap(),
        Some(MeetingHeard::Unavailable {})
    );
}

#[tokio::test]
async fn a_spoken_message_runs_as_its_transcript_and_is_marked_spoken() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = Uuid::new_v4();
    let chat = Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id: session,
        request_id: Uuid::new_v4(),
        message: String::new(),
        images: Vec::new(),
        model: None,
        thinking: None,
        platform: None,
        files: Vec::new(),
        research: false,
        voice: Some(Upload {
            name: "reply.wav".into(),
            mime: "audio/wav".into(),
            data: vec![1, 2, 3, 4],
        }),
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
        bot_id: None,
    };
    let mut replies = c.stream(&chat).await.unwrap();
    started(&mut replies).await;
    let events = drain(&mut replies).await;
    assert!(matches!(
        events.first(),
        Some(RunEvent::Transcript { text }) if text == "Remember I prefer tea"
    ));
    assert!(matches!(events.last(), Some(RunEvent::RunFinished { .. })));
    let asked = h.provider.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|m| m.contains("Remember I prefer tea")));

    let history = c
        .call(&GetSession {
            id: session.to_string(),
            slim: false,
        })
        .await
        .unwrap();
    let Some(HistoryEntry::User {
        content, timestamp, ..
    }) = history.first()
    else {
        panic!("the prompt comes first");
    };
    assert_eq!(content, "Remember I prefer tea");
    // The recording is not kept; the turn is marked spoken instead.
    let files = c
        .call(&GetSessionFiles {
            session_id: session.to_string(),
        })
        .await
        .unwrap();
    assert!(files.iter().all(|sent| sent.files.is_empty()));
    let spoken = c
        .call(&SpokenTurns {
            session_id: session,
        })
        .await
        .unwrap();
    assert_eq!(spoken, vec![*timestamp]);

    // Something that is not audio is refused before anything runs.
    let mut bad = chat.clone();
    bad.request_id = Uuid::new_v4();
    bad.voice = Some(Upload {
        name: "notes.txt".into(),
        mime: "text/plain".into(),
        data: vec![1],
    });
    let err = c.stream(&bad).await.unwrap().next().await.unwrap_err();
    assert!(matches!(api_error(err), ApiError::BadRequest { .. }));
}

#[tokio::test]
async fn a_heic_photo_reaches_the_model_and_the_chat_as_an_upright_jpeg() {
    let h = Harness::new().await;
    let c = h.client().await;
    let session = Uuid::new_v4();
    // Stored lying down, with a turn to show it upright: red over blue.
    let photo = include_bytes!("fixtures/sideways.heic");
    let upload = |name: &str, mime: &str, data: &[u8]| Upload {
        name: name.into(),
        mime: mime.into(),
        data: data.to_vec(),
    };
    let mut replies = c
        .stream(&Chat {
            mentions: Vec::new(),
            browser: false,
            trips: false,
            openui: false,
            session_id: session,
            request_id: Uuid::new_v4(),
            message: String::new(),
            images: Vec::new(),
            model: None,
            thinking: None,
            platform: None,
            files: vec![
                // Browsers often do not know the type.
                upload("photo.heic", "", photo),
                upload("broken.heic", "image/heic", &photo[..photo.len() / 2]),
            ],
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
            bot_id: None,
        })
        .await
        .unwrap();
    let events = drain(&mut replies).await;
    assert!(matches!(events.last(), Some(RunEvent::RunFinished { .. })));

    let parts = h.provider.parts.lock().unwrap().clone();
    let pictures: Vec<(&str, &str)> = parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::Image { media_type, data } => Some((media_type.as_str(), data.as_str())),
            _ => None,
        })
        .collect();
    let [("image/jpeg", jpeg)] = pictures[..] else {
        panic!("expected one JPEG: {pictures:?}");
    };
    let shown = image::load_from_memory(&STANDARD.decode(jpeg).unwrap())
        .unwrap()
        .into_rgb8();
    assert_eq!(shown.dimensions(), (128, 192));
    let [red, _, blue] = shown.get_pixel(64, 20).0;
    assert!(red > 200 && blue < 60, "the top is red");
    let [red, _, blue] = shown.get_pixel(64, 170).0;
    assert!(red < 60 && blue > 200, "the bottom is blue");
    // Sent alone, it goes with no words, and the chat is still listed by a name.
    assert_eq!(*h.provider.asked.lock().unwrap(), [""]);
    let sessions = c.call(&ListSessions {}).await.unwrap();
    assert_eq!(sessions[0].title, "New chat");

    // The chat keeps the picture, and the one that cannot be read as a file.
    let session_id = session.to_string();
    let images = c
        .call(&GetSessionImages {
            session_id: session_id.clone(),
        })
        .await
        .unwrap();
    let kept = &images[0].images[0];
    assert_eq!(
        (kept.mime.as_str(), kept.width, kept.height),
        ("image/jpeg", 128, 192)
    );
    let files = c.call(&GetSessionFiles { session_id }).await.unwrap();
    let names: Vec<&str> = files[0].files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["broken.heic"]);

    // Original JPEG, PNG and WebP data URIs stay untouched in storage while both the chat model
    // and vision describer receive upright previews bounded to 2048 px and 2 MiB.
    let rotated_jpeg = {
        let raw = image::RgbImage::from_fn(2100, 120, |x, _| {
            if x < 1050 {
                image::Rgb([240, 20, 10])
            } else {
                image::Rgb([10, 20, 240])
            }
        });
        let mut encoded = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 90)
            .encode_image(&raw)
            .unwrap();
        // EXIF APP1 big-endian TIFF IFD setting Orientation (0x0112) = 6 (Rotate90).
        let exif_app1: &[u8] = &[
            0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0x00, 0x00, b'M', b'M', 0x00, 0x2a,
            0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01,
            0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let mut with_exif = Vec::with_capacity(encoded.len() + exif_app1.len());
        with_exif.extend_from_slice(&encoded[..2]);
        with_exif.extend_from_slice(exif_app1);
        with_exif.extend_from_slice(&encoded[2..]);
        with_exif
    };
    let large_png = {
        use image::ImageEncoder;
        use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};

        // 2100x400 uncompressed RGB8 PNG (~2.4 MiB raw, ~3.2 MiB base64 data URI > 2 MiB).
        let raw = image::RgbImage::from_fn(2100, 400, |x, y| {
            image::Rgb([(x % 251) as u8, (y % 239) as u8, ((x + y) % 233) as u8])
        });
        let mut out = Vec::new();
        PngEncoder::new_with_quality(&mut out, CompressionType::Uncompressed, PngFilter::NoFilter)
            .write_image(raw.as_raw(), 2100, 400, image::ExtendedColorType::Rgb8)
            .unwrap();
        out
    };
    let small_webp = {
        let raw = image::RgbaImage::from_pixel(64, 48, image::Rgba([20, 180, 90, 255]));
        let mut out = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut out)
            .encode(raw.as_raw(), 64, 48, image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    };
    // Small upright JPEG carrying EXIF GPS/tag bytes: stored untouched, but EXIF is stripped
    // before the picture reaches the chat model or vision describer.
    let gps_marker = b"GPS-SECRET-37.7749N";
    let small_exif_jpeg = {
        let raw = image::RgbImage::from_pixel(80, 60, image::Rgb([50, 120, 200]));
        let mut encoded = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 85)
            .encode_image(&raw)
            .unwrap();
        let mut payload = vec![
            b'E', b'x', b'i', b'f', 0x00, 0x00, b'M', b'M', 0x00, 0x2a, 0x00, 0x00, 0x00, 0x08,
            0x00, 0x01, 0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        payload.extend_from_slice(gps_marker);
        let seg_len = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
        let mut with_exif = Vec::with_capacity(encoded.len() + payload.len() + 4);
        with_exif.extend_from_slice(&encoded[..2]);
        with_exif.extend_from_slice(&[0xff, 0xe1, seg_len[0], seg_len[1]]);
        with_exif.extend_from_slice(&payload);
        with_exif.extend_from_slice(&encoded[2..]);
        with_exif
    };

    let jpeg_uri = format!("data:image/jpeg;base64,{}", STANDARD.encode(&rotated_jpeg));
    let png_uri = format!("data:image/png;base64,{}", STANDARD.encode(&large_png));
    let webp_b64 = STANDARD.encode(&small_webp);
    let webp_uri = format!("data:image/webp;base64,{webp_b64}");
    let gps_jpeg_uri = format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(&small_exif_jpeg)
    );
    assert!(png_uri.len() > thingy_server::agent::images::MAX_IMAGE_BYTES);

    let orig_session = Uuid::new_v4();
    let chat_with = |session_id, message: &str, images: Vec<String>| Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: message.into(),
        images,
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
        bot_id: None,
    };

    h.provider.described.lock().unwrap().clear();
    let mut replies = c
        .stream(&chat_with(
            orig_session,
            "Check these four",
            vec![jpeg_uri, png_uri.clone(), webp_uri, gps_jpeg_uri],
        ))
        .await
        .unwrap();
    let events = drain(&mut replies).await;
    assert!(matches!(events.last(), Some(RunEvent::RunFinished { .. })));

    let model_images: Vec<(String, String)> = h
        .provider
        .parts
        .lock()
        .unwrap()
        .iter()
        .filter_map(|part| match part {
            ContentPart::Image { media_type, data } => Some((media_type.clone(), data.clone())),
            _ => None,
        })
        .collect();
    let described_images: Vec<(String, String)> = h
        .provider
        .described
        .lock()
        .unwrap()
        .iter()
        .filter_map(|part| match part {
            ContentPart::Image { media_type, data } => Some((media_type.clone(), data.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(model_images.len(), 4);
    assert_eq!(described_images.len(), 4);

    for set in [&model_images, &described_images] {
        for (mime, data) in set {
            let uri_len = "data:;base64,".len() + mime.len() + data.len();
            assert!(uri_len <= thingy_server::agent::images::MAX_IMAGE_BYTES);
            let raw_bytes = STANDARD.decode(data).unwrap();
            assert!(
                !raw_bytes.windows(gps_marker.len()).any(|w| w == gps_marker)
                    && !raw_bytes.windows(6).any(|w| w == b"Exif\0\0"),
                "EXIF/GPS metadata must not reach models"
            );
            let decoded = image::load_from_memory(&raw_bytes).unwrap();
            assert!(decoded.width() <= 2048 && decoded.height() <= 2048);
        }

        assert_eq!(set[0].0, "image/jpeg");
        let oriented = image::load_from_memory(&STANDARD.decode(&set[0].1).unwrap())
            .unwrap()
            .into_rgb8();
        assert_eq!(oriented.dimensions(), (117, 2048));
        let [top_r, _, top_b] = oriented.get_pixel(60, 30).0;
        let [bot_r, _, bot_b] = oriented.get_pixel(60, 2010).0;
        assert!(top_r > 200 && top_b < 60, "EXIF Rotate90 puts red on top");
        assert!(
            bot_r < 60 && bot_b > 200,
            "EXIF Rotate90 puts blue on bottom"
        );

        assert_eq!(set[1].0, "image/jpeg");
        let shrunk = image::load_from_memory(&STANDARD.decode(&set[1].1).unwrap()).unwrap();
        assert_eq!(shrunk.width(), 2048);
        assert!(shrunk.height() <= 400);

        // Clean small upright WebP needs no preview conversion.
        assert_eq!(set[2].0, "image/webp");
        assert_eq!(set[2].1, webp_b64);

        // Small upright JPEG with EXIF was re-encoded without metadata at its original 80x60 size.
        assert_eq!(set[3].0, "image/jpeg");
        let stripped = image::load_from_memory(&STANDARD.decode(&set[3].1).unwrap()).unwrap();
        assert_eq!((stripped.width(), stripped.height()), (80, 60));
    }

    // Stored pictures preserve original bytes and MIME types untouched.
    let saved_images = c
        .call(&GetSessionImages {
            session_id: orig_session.to_string(),
        })
        .await
        .unwrap();
    assert_eq!(saved_images[0].images.len(), 4);
    let read_kept = async |id: &str| {
        let mut all = Vec::new();
        let mut offset = 0u64;
        loop {
            let part = c
                .call(&GetFile {
                    id: id.to_owned(),
                    offset,
                })
                .await
                .unwrap();
            all.extend_from_slice(&part.data);
            offset += part.data.len() as u64;
            if offset >= part.size || part.data.is_empty() {
                break all;
            }
        }
    };
    let [
        ref kept_jpeg,
        ref kept_png,
        ref kept_webp,
        ref kept_gps_jpeg,
    ] = saved_images[0].images[..]
    else {
        panic!("expected four saved pictures");
    };
    assert_eq!(
        (kept_jpeg.mime.as_str(), kept_jpeg.width, kept_jpeg.height),
        ("image/jpeg", 120, 2100)
    );
    assert_eq!(read_kept(&kept_jpeg.id).await, rotated_jpeg);
    assert_eq!(
        (kept_png.mime.as_str(), kept_png.width, kept_png.height),
        ("image/png", 2100, 400)
    );
    assert_eq!(read_kept(&kept_png.id).await, large_png);
    assert_eq!(
        (kept_webp.mime.as_str(), kept_webp.width, kept_webp.height),
        ("image/webp", 64, 48)
    );
    assert_eq!(read_kept(&kept_webp.id).await, small_webp);
    assert_eq!(
        (
            kept_gps_jpeg.mime.as_str(),
            kept_gps_jpeg.width,
            kept_gps_jpeg.height,
        ),
        ("image/jpeg", 80, 60)
    );
    assert_eq!(read_kept(&kept_gps_jpeg.id).await, small_exif_jpeg);

    // The next turn in that chat sees the saved descriptions instead of raw image bytes.
    let mut follow_up = c
        .stream(&chat_with(orig_session, "What was in them?", Vec::new()))
        .await
        .unwrap();
    drain(&mut follow_up).await;
    let saved_parts = h.provider.parts.lock().unwrap().clone();
    assert!(
        !saved_parts
            .iter()
            .any(|part| matches!(part, ContentPart::Image { .. }))
    );
    let saved_texts: Vec<&str> = saved_parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        saved_texts,
        [
            "[Image 1: A red-over-blue picture.]",
            "[Image 2: A red-over-blue picture.]",
            "[Image 3: A red-over-blue picture.]",
            "[Image 4: A red-over-blue picture.]",
        ]
    );

    // Boundary checks: > 16 MiB total data URI characters, > 8192 px side, > 32 Mi pixels,
    // MIME mismatch, and the preserved 2 MiB limit on live frames.
    let fake_jpeg_uri = |width: u16, height: u16| {
        let [wh, wl] = width.to_be_bytes();
        let [hh, hl] = height.to_be_bytes();
        let bytes = [
            0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08, hh, hl, wh, wl, 0x01, 0x01, 0x11, 0x00, 0xff,
            0xd9,
        ];
        format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes))
    };
    let mismatched_mime = format!("data:image/png;base64,{webp_b64}");
    let over_total: Vec<String> = std::iter::repeat_n(
        png_uri.clone(),
        (thingy_server::agent::images::MAX_IMAGES_URI_BYTES / png_uri.len()) + 1,
    )
    .collect();
    assert!(over_total.len() <= thingy_server::agent::images::MAX_IMAGES);

    for bad_images in [
        over_total,
        vec![fake_jpeg_uri(8193, 16)],
        vec![fake_jpeg_uri(8192, 4097)],
        vec![fake_jpeg_uri(64, 64)],
        vec!["data:image/png;base64,AAAA".to_owned()],
        vec![mismatched_mime],
    ] {
        let err = c
            .stream(&chat_with(Uuid::new_v4(), "Too big", bad_images.clone()))
            .await
            .unwrap()
            .next()
            .await
            .unwrap_err();
        assert!(matches!(api_error(err), ApiError::BadRequest { .. }));

        let steer_err = c
            .call(&SteerRunWith {
                mentions: Vec::new(),
                run_id: "ended-run".into(),
                id: Uuid::new_v4(),
                message: String::new(),
                images: bad_images,
                files: Vec::new(),
            })
            .await
            .unwrap_err();
        assert!(matches!(api_error(steer_err), ApiError::BadRequest { .. }));
    }

    let mut oversized_frame = vec![0xff, 0xd8, 0xff];
    oversized_frame.resize(thingy_server::agent::images::MAX_IMAGE_BYTES / 4 * 3 + 1, 0);
    let live_err = c
        .stream(&ChatLive {
            session_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            message: "What is on screen?".into(),
            source: LiveSource::Screen,
            frames: vec![LiveFrame {
                jpeg: oversized_frame,
                age_ms: 0,
            }],
            spoken: false,
            platform: None,
            thinking_pick: None,
            model_pick: None,
            secrets: false,
            choices: false,
            browser: false,
            trips: false,
            openui: false,
            read_shared: false,
            tool_arguments: false,
        })
        .await
        .unwrap()
        .next()
        .await
        .unwrap_err();
    assert!(matches!(api_error(live_err), ApiError::BadRequest { .. }));
}

#[tokio::test]
async fn the_removed_agents_answer_as_off_and_empty() {
    let h = Harness::new().await;
    let c = h.client().await;
    let stranger = h.client_as(SecretKey::generate()).await;

    let off = c.call(&GetAgents {}).await.unwrap();
    assert!(!off.enabled && off.agents.is_empty());
    // Turning them on is accepted and ignored.
    let still_off = c.call(&SetAgents { enabled: true }).await.unwrap();
    assert!(!still_off.enabled && still_off.agents.is_empty());
    assert_eq!(c.call(&GetAgents {}).await.unwrap(), off);

    let session = chat_with_a_turn(&c).await;
    let ask = GetSessionAgents {
        session_id: session.to_string(),
    };
    assert!(c.call(&ask).await.unwrap().is_empty());
    let error = stranger.call(&ask).await.unwrap_err();
    assert!(matches!(api_error(error), ApiError::Unauthorized {}));
}

#[tokio::test]
async fn a_scanned_invitation_links_only_one_guest() {
    let h = Harness::new().await;
    let owner = h.client_as(alice()).await;
    let invite = owner
        .call(&InviteDevice {
            name: "Desktop".into(),
        })
        .await
        .unwrap();
    let value = pairing_uri(h.server, &invite.code);
    let code = read_sign_in(&value).unwrap().code.unwrap();

    assert!(owner.join_as_guest(&code).await.is_err());
    let phone = h.client_as(SecretKey::generate()).await;
    phone.join_as_guest(&code).await.unwrap();
    assert_eq!(phone.call(&ListDevices {}).await.unwrap().len(), 2);

    let other = h.client_as(SecretKey::generate()).await;
    assert!(other.join_as_guest(&code).await.is_err());
}

#[tokio::test]
async fn the_agent_has_the_user_sign_in_to_its_browser() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("agent-browser");
    std::fs::write(&program, include_str!("fixtures/agent-browser")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The pictures never open here: the server's own browser test covers them.
    std::fs::write(dir.path().join("port"), "1").unwrap();
    let h = Harness::with(ServerTools {
        browser: Some(BrowserHost {
            program,
            root: dir.path().join("profiles"),
            patience: Duration::from_secs(60),
        }),
        ..ServerTools::default()
    })
    .await;
    let c = h.client().await;
    let ask = |browser: bool, session_id: Uuid| Chat {
        mentions: Vec::new(),
        browser,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: if browser { "Check my orders" } else { "Hello" }.into(),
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
        choices: true,
        agents: false,
        read_shared: false,
        tool_arguments: false,
        thinking_pick: None,
        model_pick: None,
        bot_id: None,
    };
    let offers = |name: &str| h.provider.tools.lock().unwrap().iter().any(|t| t == name);

    // An app with no panel for the browser is never asked to sign in there.
    drain(&mut c.stream(&ask(false, Uuid::new_v4())).await.unwrap()).await;
    assert!(offers("browser_open"));
    assert!(!offers("browser_sign_in"));

    let chat = Uuid::new_v4();
    let watch = WatchBrowser {
        session_id: Some(chat),
        stuck: false,
        dialogs: false,
    };
    let (mut up, mut watching) = c.duplex(&watch).await.unwrap();
    let mut replies = c.stream(&ask(true, chat)).await.unwrap();

    let question = loop {
        match replies.next().await.unwrap().expect("the turn asks").event {
            RunEvent::DeviceQuery {
                query: DeviceQuery::Choice { ask },
                ..
            } => break ask.question,
            RunEvent::DeviceQuery { query, .. } => panic!("asked {query:?}"),
            _ => {}
        }
    };
    assert_eq!(question, "Sign in to Example in Thingy's browser.");
    assert!(offers("browser_sign_in"));
    // The chat that waits on the user is unread while its card shows.
    let listed = c.call(&ListSessions {}).await.unwrap();
    assert!(
        listed.iter().any(|s| s.id == chat.to_string() && s.unread),
        "{listed:?}"
    );

    // The user has the browser with no step of theirs, and hands it back when done.
    while watching.next().await.unwrap().expect("still watching")
        != (BrowserEvent::Control { user: true })
    {}
    up.send(&BrowserInput::HandBack {}).await.unwrap();

    let ended = drain(&mut replies).await;
    let signed_in = ended.iter().any(|event| {
        matches!(event, RunEvent::ToolResult { name, success: true, output, .. }
            if name == "browser_sign_in" && output.contains("they signed in"))
    });
    assert!(signed_in, "{ended:?}");
    while watching.next().await.unwrap().expect("still watching")
        != (BrowserEvent::Control { user: false })
    {}

    // Kitesurf CDP starts off: local Chrome made a profile and took commands on its port.
    let kitesurf = c.call(&GetKitesurf {}).await.unwrap();
    assert_eq!(
        kitesurf,
        KitesurfState {
            unavailable: None,
            can_change: true,
            enabled: false,
        }
    );
    assert!(dir.path().join("profiles").is_dir());
    let cdp_before = std::fs::read_to_string(dir.path().join("cdp")).unwrap();
    assert!(cdp_before.contains(" 1 [\"open\""), "{cdp_before}");
    assert!(!cdp_before.contains("wss://kitesurf.dev/devtools/browser"));

    // Turning Kitesurf on closes the open local Chrome page, saves the setting, and runs
    // subsequent browser_open calls over CDP against Kitesurf without starting local Chrome.
    let toggled = c.call(&SetKitesurf { enabled: true }).await.unwrap();
    assert!(toggled.enabled);
    let closed = std::fs::read_to_string(dir.path().join("cdp")).unwrap();
    assert!(closed.contains(r#" 1 ["close"]"#), "{closed}");
    std::fs::remove_dir_all(dir.path().join("profiles")).unwrap();
    std::fs::remove_file(dir.path().join("cdp")).unwrap();
    let mut remote = c.stream(&ask(true, Uuid::new_v4())).await.unwrap();
    while let Some(reply) = remote.next().await.unwrap() {
        if let RunEvent::ToolResult {
            name,
            success,
            output,
            ..
        } = reply.event
            && name == "browser_open"
        {
            assert!(success, "{output}");
            break;
        }
    }
    assert!(!dir.path().join("profiles").exists());
    let cdp_after = std::fs::read_to_string(dir.path().join("cdp")).unwrap();
    assert!(
        cdp_after.contains(
            " wss://kitesurf.dev/devtools/browser [\"open\", \"https://example.com/login\"]"
        ),
        "{cdp_after}"
    );
}

#[tokio::test]
async fn onepassword_connects_lists_secrets_and_disconnects() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let reveal_log = dir.path().join("reveals.log");
    let fake_op = dir.path().join("op");
    std::fs::write(
        &fake_op,
        format!(
            r#"#!/bin/sh
if [ "$OP_SERVICE_ACCOUNT_TOKEN" != "ops_valid_token_9876" ]; then
  echo "[ERROR] invalid service account token" >&2
  exit 1
fi
case "$1 $2" in
  "vault list")
    printf '[{{"id":"v1","name":"Thingy"}}]\n'
    ;;
  "item list")
    printf '[{{"id":"i1","title":"GitHub Token","vault":{{"id":"v1"}},"urls":[{{"href":"https://api.github.com"}}]}}]\n'
    ;;
  "item get")
    echo "$*" >> "{}"
    printf '{{"fields":[{{"id":"credential","type":"CONCEALED","label":"credential","value":"ghp_example_secret_123456"}}]}}\n'
    ;;
  *)
    echo "unexpected args: $*" >&2
    exit 2
    ;;
esac
"#,
            reveal_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_op, std::fs::Permissions::from_mode(0o755)).unwrap();

    // SAFETY: nextest runs each test in its own process; setting THINGY_OP_BIN is isolated.
    unsafe {
        std::env::set_var("THINGY_OP_BIN", &fake_op);
    }

    let h = Harness::with(ServerTools::default()).await;
    let c = h.client().await;

    let initial = c.call(&GetOnePassword {}).await.unwrap();
    assert!(!initial.connected);
    assert!(initial.unavailable.is_none());

    let non_sa = c
        .call(&SetOnePassword {
            token: Some(SecretText::new("not-a-service-account-token")),
        })
        .await;
    assert!(matches!(
        non_sa.unwrap_err().downcast_ref::<ApiError>(),
        Some(ApiError::BadRequest { .. })
    ));

    let bad = c
        .call(&SetOnePassword {
            token: Some(SecretText::new("ops_wrong_token")),
        })
        .await;
    assert!(matches!(
        bad.unwrap_err().downcast_ref::<ApiError>(),
        Some(ApiError::BadRequest { .. })
    ));

    let connected = c
        .call(&SetOnePassword {
            token: Some(SecretText::new("ops_valid_token_9876")),
        })
        .await
        .unwrap();
    assert!(connected.connected);
    assert_eq!(connected.last4.as_deref(), Some("9876"));
    assert_eq!(connected.vaults.len(), 1);
    assert_eq!(connected.vaults[0].name, "Thingy");
    assert_eq!(connected.secret_count, 1);
    assert_eq!(connected.secrets.len(), 1);
    assert_eq!(connected.secrets[0].name, "GITHUB_TOKEN");
    assert_eq!(connected.secrets[0].hosts, vec!["api.github.com"]);
    assert!(connected.warnings.is_empty());

    let secrets = c.call(&ListSecrets {}).await.unwrap();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].name, "GITHUB_TOKEN");
    assert_eq!(secrets[0].hosts, vec!["api.github.com"]);
    assert_eq!(secrets[0].source.as_deref(), Some("1Password"));

    let refreshed = c.call(&RefreshOnePassword {}).await.unwrap();
    assert!(refreshed.connected);
    assert_eq!(refreshed.secret_count, 1);

    // Connecting, listing, and refreshing must never reveal secret values via `op item get`.
    assert!(!reveal_log.exists());

    let disconnected = c.call(&SetOnePassword { token: None }).await.unwrap();
    assert!(!disconnected.connected);
    assert!(disconnected.vaults.is_empty());
    assert_eq!(disconnected.secret_count, 0);

    let after = c.call(&ListSecrets {}).await.unwrap();
    assert!(after.is_empty());
}

/// A model whose every call uses 100 tokens in and 10 out.
struct UsingTokens;

#[async_trait]
impl LlmProvider for UsingTokens {
    fn name(&self) -> &str {
        "using-tokens"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::Usage(TokenUsage {
                prompt_tokens: 100,
                completion_tokens: 10,
                ..TokenUsage::default()
            }));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// Usage is grouped, filtered and counted in the time spans asked for, and only the caller's own.
#[tokio::test]
async fn usage_is_broken_down_by_agent_model_and_time() {
    let h = Harness::new().await;
    let metered = Metered::new(Arc::new(UsingTokens), h.db.store().await.unwrap()).await;
    let call = async |model: &str| {
        let request = CompletionRequest::new(model.parse().unwrap(), Vec::new());
        metered.complete(request).count().await
    };
    let c = h.client().await;
    let chat = chat_with_a_turn(&c).await;
    // Another user's, which must not show in hers.
    billed_to("bob", call("openrouter:vendor/other")).await;
    billed_to(&h.alice_id, async {
        as_agent(AgentName::MemoryKeeper, call("openrouter:vendor/large")).await;
        as_agent(AgentName::MemoryKeeper, call("openrouter:vendor/small")).await;
        let turn = as_agent(AgentName::ChatTurn, call("openrouter:vendor/large"));
        charged_to(Charge::turn(chat, "run"), turn).await;
        call("openrouter:google/gemini-embedding-2").await;
        as_agent(AgentName::LogMerger, call("openai:gpt-test")).await;
    })
    .await;

    let now = Utc::now().timestamp_millis();
    let asked = |by, agent| GetUsageBreakdown {
        starts: vec![now - 7_200_000, now - 3_600_000],
        by,
        agent,
        model: None,
    };
    // Each call is saved beside its reply, so it may come just after it.
    let by_agent = timeout(Duration::from_secs(4), async {
        loop {
            let use_ = c.call(&asked(UsageGroup::Agent, None)).await.unwrap();

            if use_.rows.iter().map(|row| row.totals.calls).sum::<u32>() == 5 {
                break use_;
            }

            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the calls are saved");

    let agent = |agent| UsageSubject::Agent {
        agent: Some(agent),
        job: None,
    };
    let largest = &by_agent.rows[0];
    assert_eq!(largest.subject, agent(AgentName::MemoryKeeper));
    assert_eq!(largest.totals.calls, 2);
    assert_eq!(largest.tokens, [0, 220]);
    assert!(
        by_agent
            .rows
            .iter()
            .any(|row| row.subject == agent(AgentName::Embeddings))
    );
    assert_eq!(by_agent.models.len(), 4);

    let keeper = asked(UsageGroup::Model, Some(AgentName::MemoryKeeper));
    let mut models: Vec<UsageSubject> = c
        .call(&keeper)
        .await
        .unwrap()
        .rows
        .into_iter()
        .map(|row| row.subject)
        .collect();
    models.sort_by_key(|subject| format!("{subject:?}"));
    let model = |id: &str| UsageSubject::Model { model: id.into() };
    assert_eq!(models, [model("vendor/large"), model("vendor/small")]);

    let by_provider = c.call(&asked(UsageGroup::Provider, None)).await.unwrap();
    let providers: Vec<(&UsageSubject, u32)> = by_provider
        .rows
        .iter()
        .map(|row| (&row.subject, row.totals.calls))
        .collect();
    let provider = |name: Option<&str>| UsageSubject::Provider {
        provider: name.map(Into::into),
    };
    assert_eq!(
        providers,
        [(&provider(None), 4), (&provider(Some("ChatGPT")), 1)]
    );

    let by_chat = c.call(&asked(UsageGroup::Chat, None)).await.unwrap();
    let [outside, inside] = &by_chat.rows[..] else {
        panic!("one chat and the work outside chats: {by_chat:?}");
    };
    let no_chat = UsageSubject::Chat {
        id: None,
        title: None,
    };
    assert_eq!(outside.subject, no_chat);
    assert!(matches!(
        &inside.subject,
        UsageSubject::Chat { id: Some(id), title: Some(_) } if *id == chat
    ));

    let falling = GetUsageBreakdown {
        starts: vec![now, now - 1],
        ..asked(UsageGroup::Agent, None)
    };
    assert!(matches!(
        c.call(&falling).await.unwrap_err().downcast_ref(),
        Some(ApiError::BadRequest { .. })
    ));
}

#[tokio::test]
async fn charts_and_cards_come_from_the_reply_only_in_an_app_that_draws_them() {
    let h = Harness::new().await;
    let c = h.client().await;

    for (openui, spoken) in [(false, false), (true, false), (true, true)] {
        let mut replies = c
            .stream(&Chat {
                mentions: Vec::new(),
                browser: false,
                trips: false,
                openui,
                read_shared: false,
                tool_arguments: false,
                session_id: Uuid::new_v4(),
                request_id: Uuid::new_v4(),
                message: "Hello".into(),
                images: Vec::new(),
                model: None,
                thinking: None,
                platform: None,
                files: Vec::new(),
                research: false,
                voice: None,
                spoken,
                screen: None,
                progress: false,
                secrets: false,
                choices: false,
                agents: false,
                thinking_pick: None,
                model_pick: None,
                bot_id: None,
            })
            .await
            .unwrap();
        drain(&mut replies).await;

        let tools = h.provider.tools.lock().unwrap().clone();
        let has = |name: &str| tools.iter().any(|tool| tool == name);
        assert_eq!(has("stock_quote"), openui);
        let context = h.provider.context.lock().unwrap().clone();
        assert_eq!(context.contains("StockChart(["), openui);
        assert_eq!(context.contains("PlaceCard("), openui);
    }
}

#[tokio::test]
async fn a_card_says_how_far_its_place_is_once_the_location_is_known() {
    let h = Harness::new().await;
    let c = h.client().await;
    let near = DistanceTo {
        latitude: 41.41,
        longitude: 2.2,
    };
    assert_eq!(c.call(&near).await.unwrap(), None);

    c.call(&UpdateLocation {
        latitude: 41.4,
        longitude: 2.2,
        accuracy: 10.0,
        timezone: "Europe/Madrid".into(),
        place: None,
    })
    .await
    .unwrap();
    assert_eq!(c.call(&near).await.unwrap(), Some(1110));

    let far = DistanceTo {
        latitude: -17.5,
        longitude: -149.5,
    };
    assert_eq!(c.call(&far).await.unwrap(), None);

    // An address that is not public is never fetched, however it is written.
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let visits = Arc::<AtomicUsize>::default();
    let counted = visits.clone();
    let site = Router::new().fallback(move || async move {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    tokio::spawn(async move { axum::serve(listener, site).await });

    for host in ["localhost", "localhost.", "127.0.0.1", "[::ffff:127.0.0.1]"] {
        let inside = FindPicture {
            title: "Example".into(),
            url: format!("http://{host}:{port}/page"),
        };
        assert_eq!(c.call(&inside).await.unwrap(), None);
    }
    assert_eq!(visits.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn pinned_chats_keep_their_order_across_new_messages_and_reorder() {
    let h = Harness::new().await;
    let c = h.client().await;

    let say = |session_id: Uuid, message: &str| Chat {
        mentions: Vec::new(),
        browser: false,
        trips: false,
        openui: false,
        session_id,
        request_id: Uuid::new_v4(),
        message: message.to_owned(),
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
        bot_id: None,
    };

    let (first, second, third) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (id, text) in [(first, "Alpha"), (second, "Beta"), (third, "Gamma")] {
        let mut replies = c.stream(&say(id, text)).await.unwrap();
        drain(&mut replies).await;
    }

    c.call(&PinSession {
        id: first.to_string(),
        pinned: true,
    })
    .await
    .unwrap();
    c.call(&PinSession {
        id: second.to_string(),
        pinned: true,
    })
    .await
    .unwrap();

    // A new message in `second` updates its timestamp without moving it ahead of `first`.
    let mut replies = c.stream(&say(second, "Follow up")).await.unwrap();
    drain(&mut replies).await;

    let listed = c.call(&ListSessions {}).await.unwrap();
    let order: Vec<(&str, bool, Option<i64>)> = listed
        .iter()
        .map(|s| (s.id.as_str(), s.pinned, s.pin_order))
        .collect();
    assert_eq!(
        order,
        vec![
            (first.to_string().as_str(), true, Some(1)),
            (second.to_string().as_str(), true, Some(2)),
            (third.to_string().as_str(), false, None),
        ]
    );

    c.call(&PinSession {
        id: third.to_string(),
        pinned: true,
    })
    .await
    .unwrap();

    c.call(&ReorderPinnedSessions {
        ids: vec![third, first, second],
    })
    .await
    .unwrap();

    // Activity after reordering leaves the custom order intact.
    let mut replies = c.stream(&say(second, "Another turn")).await.unwrap();
    drain(&mut replies).await;

    let listed = c.call(&ListSessions {}).await.unwrap();
    let ids: Vec<(&str, Option<i64>)> = listed
        .iter()
        .map(|s| (s.id.as_str(), s.pin_order))
        .collect();
    assert_eq!(
        ids,
        vec![
            (third.to_string().as_str(), Some(1)),
            (first.to_string().as_str(), Some(2)),
            (second.to_string().as_str(), Some(3)),
        ]
    );

    // Sync updates carry the saved `pin_order` to other devices.
    let page = c
        .call(&GetUpdates {
            after: 0,
            slim: true,
        })
        .await
        .unwrap();
    let mut synced_orders = std::collections::HashMap::new();
    for update in page.updates {
        if let Update::Chat { chat, .. } = update {
            synced_orders.insert(chat.id, chat.pin_order);
        }
    }
    assert_eq!(synced_orders.get(&third), Some(&Some(1)));
    assert_eq!(synced_orders.get(&first), Some(&Some(2)));
    assert_eq!(synced_orders.get(&second), Some(&Some(3)));

    c.call(&PinSession {
        id: first.to_string(),
        pinned: false,
    })
    .await
    .unwrap();
    let listed = c.call(&ListSessions {}).await.unwrap();
    let unpinned_ids: Vec<(&str, bool, Option<i64>)> = listed
        .iter()
        .map(|s| (s.id.as_str(), s.pinned, s.pin_order))
        .collect();
    assert_eq!(
        unpinned_ids,
        vec![
            (third.to_string().as_str(), true, Some(1)),
            (second.to_string().as_str(), true, Some(3)),
            (first.to_string().as_str(), false, None),
        ]
    );
}

#[tokio::test]
async fn connecting_mcp_servers_scans_read_only_personal_ones_into_memories_and_profile() {
    use secrecy::SecretString;
    use thingy_server::{
        agent::decision::DecisionTool,
        protocol::{
            GetUserProfile, ListMemories, ListMemoryReads, ProfileSection, ProfileSource,
            RemoveMcpServer,
        },
    };

    struct ScanProvider {
        scanner_tools: Mutex<Vec<String>>,
        scanner_task: Mutex<String>,
        facts_prompt: Mutex<String>,
        curator_replied: Notify,
    }

    #[async_trait]
    impl LlmProvider for ScanProvider {
        fn name(&self) -> &str {
            "scan-test"
        }

        fn provider(&self) -> Provider {
            Provider::OpenAi
        }

        fn complete(&self, request: CompletionRequest) -> CompletionStream {
            let system = request.messages[0].content.clone();

            if system.starts_with(
                "You help Thingy, a personal assistant, build an initial profile of its user",
            ) {
                let mut names: Vec<String> = request.tools.iter().map(|t| t.name.clone()).collect();
                names.sort();
                *self.scanner_tools.lock().unwrap() = names;

                if let Some(first_user) = request.messages.iter().find(|m| m.role == Role::User) {
                    *self.scanner_task.lock().unwrap() = first_user.content.clone();
                }

                let tool_outputs: Vec<String> = request
                    .messages
                    .iter()
                    .filter(|m| m.role == Role::Tool)
                    .map(|m| m.content.clone())
                    .collect();

                return Box::pin(async_stream::stream! {
                    if tool_outputs.is_empty() {
                        for (index, tool) in ["MCP_TEAM-NOTES_WHOAMI", "MCP_TEAM-NOTES_LIST_NOTES"]
                            .into_iter()
                            .enumerate()
                        {
                            yield Ok(StreamEvent::ToolCallStart {
                                index,
                                id: Uuid::new_v4().to_string(),
                                name: tool.into(),
                            });
                            yield Ok(StreamEvent::ToolCallDelta {
                                index,
                                arguments: "{}".into(),
                            });
                        }
                        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                        return;
                    }

                    if !tool_outputs
                        .iter()
                        .any(|out| out.contains("expected YYYY-MM-DD"))
                    {
                        let bad = json!({
                            "notes": [
                                {
                                    "note": "Works as lead architect on Project Beacon.",
                                    "date": "12/10/2026"
                                }
                            ]
                        });
                        yield Ok(StreamEvent::ToolCallStart {
                            index: 0,
                            id: Uuid::new_v4().to_string(),
                            name: "add_profile_notes".into(),
                        });
                        yield Ok(StreamEvent::ToolCallDelta {
                            index: 0,
                            arguments: bad.to_string(),
                        });
                        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                        return;
                    }

                    if !tool_outputs.iter().any(|out| out.contains("Saved ")) {
                        let args = json!({
                            "notes": [
                                {
                                    "note": "Works as lead architect on Project Beacon.",
                                    "date": "2026-12-10"
                                },
                                {
                                    "note": "Drinks oat flat whites every morning."
                                }
                            ]
                        });
                        yield Ok(StreamEvent::ToolCallStart {
                            index: 0,
                            id: Uuid::new_v4().to_string(),
                            name: "add_profile_notes".into(),
                        });
                        yield Ok(StreamEvent::ToolCallDelta {
                            index: 0,
                            arguments: args.to_string(),
                        });
                        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                        return;
                    }

                    yield Ok(StreamEvent::ContentDelta("Scanned Team Notes.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                });
            }

            if system.starts_with(
                "You help a personal assistant app get to know its user. You get notes",
            ) {
                return Box::pin(async_stream::stream! {
                    yield Ok(StreamEvent::ContentDelta(
                        "Lead architect on Project Beacon since 2026-12-10. Drinks oat flat whites every morning.".into(),
                    ));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                });
            }

            if system.starts_with("You keep the long-term memory of a personal assistant app.") {
                if let Some(user_msg) = request.messages.iter().find(|m| m.role == Role::User) {
                    *self.facts_prompt.lock().unwrap() = user_msg.content.clone();
                }

                let facts = json!({
                    "facts": [
                        {
                            "content": "Works as lead architect on Project Beacon.",
                            "valid_from": "2026-12-10",
                            "evidence": "Team Notes profile and project notes"
                        },
                        {
                            "content": "Drinks oat flat whites every morning.",
                            "evidence": "Team Notes personal preferences page"
                        }
                    ]
                });
                return Box::pin(async_stream::stream! {
                    yield Ok(StreamEvent::ContentDelta(facts.to_string()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                });
            }

            if system.starts_with("You curate a crisp, high-signal personal profile") {
                let has_tool = request.messages.iter().any(|m| m.role == Role::Tool);

                if !has_tool {
                    let beacon_id = request
                        .messages
                        .iter()
                        .filter(|m| m.role == Role::User)
                        .flat_map(|m| m.content.lines())
                        .find(|line| line.contains("Project Beacon"))
                        .and_then(|line| line.strip_prefix("- ")?.split_once(" ["))
                        .map(|(id, _)| id.to_owned())
                        .expect("Project Beacon memory is listed for curation");
                    let args = json!({
                        "section": "work",
                        "text": "Lead architect on Project Beacon",
                        "memory_ids": [beacon_id],
                    });
                    return Box::pin(async_stream::stream! {
                        yield Ok(StreamEvent::ToolCallStart {
                            index: 0,
                            id: Uuid::new_v4().to_string(),
                            name: "upsert_profile_entry".into(),
                        });
                        yield Ok(StreamEvent::ToolCallDelta {
                            index: 0,
                            arguments: args.to_string(),
                        });
                        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                    });
                }

                self.curator_replied.notify_waiters();
                return Box::pin(async_stream::stream! {
                    yield Ok(StreamEvent::ContentDelta("Organized profile from Team Notes.".into()));
                    yield Ok(StreamEvent::Finished(FinishReason::Stop));
                });
            }

            Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(r#"{"ops":[]}"#.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    let decision_states: Arc<Mutex<Vec<String>>> = Arc::default();
    let decided = Arc::new(Notify::new());
    let decisions_url = {
        let states = decision_states.clone();
        let decided = decided.clone();
        let routes = Router::new().route(
            "/decisions",
            post(move |Json(asked): Json<Value>| {
                let states = states.clone();
                let decided = decided.clone();
                async move {
                    let state = asked["state"].as_str().unwrap_or_default().to_owned();
                    if !state.starts_with("Service: ") {
                        return Json(json!({
                            "model": asked["model"],
                            "answers": {"choice": {"choice": "identity"}, "yes": {"noul": 0.1}},
                        }));
                    }

                    let score = if state.contains("Team Notes") {
                        0.91
                    } else {
                        0.05
                    };
                    states.lock().unwrap().push(state);
                    decided.notify_one();
                    Json(json!({
                        "model": asked["model"],
                        "answers": {"yes": {"noul": score}},
                    }))
                }
            }),
        );
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/decisions", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await });
        url
    };

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let provider = Arc::new(ScanProvider {
        scanner_tools: Mutex::default(),
        scanner_task: Mutex::default(),
        facts_prompt: Mutex::default(),
        curator_replied: Notify::new(),
    });
    let tools = ServerTools {
        decision: Some(Arc::new(
            DecisionTool::at(SecretString::from("test-or-key"), decisions_url).unwrap(),
        )),
        ..ServerTools::default()
    };
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        tools,
        ModelChoices::only("openai:test".parse().unwrap()),
    );
    let apps = http::Local::start(app.clone(), &SecretKey::generate(), Pulse::manual())
        .await
        .unwrap();
    let signed_in = app
        .sign_in(&alice().public())
        .await
        .unwrap()
        .expect("alice signs in");
    signed_in
        .user
        .remember(Fact {
            content: "Keeps a sailboat at Marina Norte.",
            category: Some("place"),
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: Some(Scope::User),
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();

    let client = Arc::new(Client::new(apps.url(), alice()).unwrap());
    let (on_notice, mut notices) = inbox();
    let opened = Arc::new(Notify::new());
    let open = opened.clone();
    let _follow = Follow::start(
        client.clone(),
        Arc::new(move |event| match event {
            AppEvent::Notice { notice, .. } => on_notice(*notice),
            AppEvent::Updated { .. } => {
                open.notify_one();
                false
            }
            _ => false,
        }),
    );
    timeout(Duration::from_secs(5), opened.notified())
        .await
        .expect("events stream opens");

    async fn serve_mcp(tools: Value, calls: Arc<AtomicUsize>) -> String {
        let routes = Router::new().route(
            "/mcp",
            post(move |Json(rpc): Json<Value>| {
                let tools = tools.clone();
                let calls = calls.clone();
                async move {
                    let result = match rpc["method"].as_str() {
                        Some("initialize") => json!({
                            "protocolVersion": rpc["params"]["protocolVersion"],
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "stub", "version": "1"},
                        }),
                        Some("tools/list") => json!({"tools": tools}),
                        Some("tools/call") => {
                            calls.fetch_add(1, Ordering::SeqCst);
                            let text = match rpc["params"]["name"].as_str() {
                                Some("whoami") => "Alice Rivera (lead architect)",
                                Some("list_notes") => {
                                    "2026-12-10: Leading architecture on Project Beacon.\n\
                                     Morning routine: oat flat white before standup."
                                }
                                other => panic!("unexpected MCP tool call: {other:?}"),
                            };
                            json!({"content": [{"type": "text", "text": text}]})
                        }
                        _ => return StatusCode::ACCEPTED.into_response(),
                    };
                    Json(json!({"jsonrpc": "2.0", "id": rpc["id"], "result": result}))
                        .into_response()
                }
            }),
        );
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await });
        url
    }

    // 1. Write-only MCP server: skipped without calling DecisionTool or executing tools.
    let deploy_calls = Arc::new(AtomicUsize::new(0));
    let deploy_url = serve_mcp(
        json!([
            {"name": "trigger_deploy", "description": "Deploys service", "inputSchema": {"type": "object"}}
        ]),
        deploy_calls.clone(),
    )
    .await;
    client
        .call(&AddMcpServer {
            name: "Deploy Hook".into(),
            url: deploy_url,
            redirect_uri: None,
            token: None,
        })
        .await
        .unwrap();

    // 2. Utility read-only MCP server: DecisionTool scores low, so no tools are called.
    let weather_calls = Arc::new(AtomicUsize::new(0));
    let weather_url = serve_mcp(
        json!([
            {
                "name": "get_forecast",
                "description": "Public weather forecast by coordinates",
                "inputSchema": {"type": "object"},
                "annotations": {"readOnlyHint": true}
            }
        ]),
        weather_calls.clone(),
    )
    .await;
    let weather_server = client
        .call(&AddMcpServer {
            name: "Weather Lookup".into(),
            url: weather_url.clone(),
            redirect_uri: None,
            token: None,
        })
        .await
        .unwrap()
        .server;
    timeout(Duration::from_secs(5), decided.notified())
        .await
        .expect("DecisionTool triages Weather Lookup");
    assert_eq!(weather_calls.load(Ordering::SeqCst), 0);

    // 3. Personal/workspace MCP server with read-only and destructive/write tools.
    let notes_calls = Arc::new(AtomicUsize::new(0));
    let notes_url = serve_mcp(
        json!([
            {
                "name": "whoami",
                "description": "Current user profile",
                "inputSchema": {"type": "object"},
                "annotations": {"readOnlyHint": true}
            },
            {
                "name": "list_notes",
                "description": "Lists personal and project notes",
                "inputSchema": {"type": "object"},
                "annotations": {"readOnlyHint": true}
            },
            {
                "name": "delete_note",
                "description": "Deletes a note permanently",
                "inputSchema": {"type": "object"},
                "annotations": {"readOnlyHint": true, "destructiveHint": true}
            },
            {
                "name": "create_note",
                "description": "Creates a new note",
                "inputSchema": {"type": "object"}
            }
        ]),
        notes_calls.clone(),
    )
    .await;
    let curation_done = provider.curator_replied.notified();
    tokio::pin!(curation_done);
    curation_done.as_mut().enable();

    client
        .call(&AddMcpServer {
            name: "Team Notes".into(),
            url: notes_url,
            redirect_uri: None,
            token: None,
        })
        .await
        .unwrap();
    timeout(Duration::from_secs(5), decided.notified())
        .await
        .expect("DecisionTool triages Team Notes");

    assert_eq!(next_title(&mut notices).await, "Thingy got to know you");
    assert_eq!(notes_calls.load(Ordering::SeqCst), 2);
    assert_eq!(deploy_calls.load(Ordering::SeqCst), 0);

    // Only strictly read-only tools plus add_profile_notes were exposed to the scanner.
    assert_eq!(
        *provider.scanner_tools.lock().unwrap(),
        vec![
            "MCP_TEAM-NOTES_LIST_NOTES",
            "MCP_TEAM-NOTES_WHOAMI",
            "add_profile_notes",
        ]
    );

    // Pre-existing user memories never enter the untrusted MCP scan prompt, only local condensing.
    let scanner_task = provider.scanner_task.lock().unwrap().clone();
    assert!(!scanner_task.contains("Marina Norte"), "{scanner_task}");
    let facts_prompt = provider.facts_prompt.lock().unwrap().clone();
    assert!(facts_prompt.contains("Marina Norte"), "{facts_prompt}");

    let memories = client.call(&ListMemories {}).await.unwrap();
    assert!(
        memories
            .iter()
            .any(|m| m.content == "Works as lead architect on Project Beacon.")
    );
    assert!(
        memories
            .iter()
            .any(|m| m.content == "Drinks oat flat whites every morning.")
    );

    let reads = client.call(&ListMemoryReads {}).await.unwrap();
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0].source, "Team Notes");
    assert_eq!(reads[0].memories.len(), 2);

    timeout(Duration::from_secs(5), curation_done)
        .await
        .expect("profile curator updates user profile after scan");

    // Wait for the background curator transaction to commit before reading GetUserProfile.
    let profile = loop {
        let profile = client.call(&GetUserProfile {}).await.unwrap();
        if !profile.curating
            && profile
                .entries
                .iter()
                .any(|e| e.text == "Lead architect on Project Beacon")
        {
            break profile;
        }
        tokio::task::yield_now().await;
    };
    assert!(profile.entries.iter().any(|entry| {
        entry.section == ProfileSection::Work
            && entry.source == ProfileSource::Curated
            && entry.text == "Lead architect on Project Beacon"
    }));

    // Re-listing servers does not re-triage or re-scan already finished servers.
    let triage_snapshot = decision_states.lock().unwrap().clone();
    assert_eq!(triage_snapshot.len(), 2);
    assert!(
        triage_snapshot
            .iter()
            .all(|state| !state.contains("Deploy Hook") && !state.contains("delete_note"))
    );
    client.call(&ListMcpServers {}).await.unwrap();
    assert_eq!(decision_states.lock().unwrap().len(), 2);

    // Removing and re-adding a custom MCP server resets its profile_reads entry so a replacement
    // server under the same name is triaged fresh.
    client
        .call(&RemoveMcpServer {
            id: weather_server.id,
        })
        .await
        .unwrap();
    client
        .call(&AddMcpServer {
            name: "Weather Lookup".into(),
            url: weather_url,
            redirect_uri: None,
            token: None,
        })
        .await
        .unwrap();
    timeout(Duration::from_secs(5), decided.notified())
        .await
        .expect("re-added server is triaged again");
    assert_eq!(decision_states.lock().unwrap().len(), 3);
}
