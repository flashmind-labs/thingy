use async_trait::async_trait;
use flashmind::memory::EmbeddingProvider;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, ContentPart, FinishReason, LlmProvider,
    Provider, Role, StreamEvent, SttRequest,
};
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
    agent::models::ModelChoices,
    api::http,
    app::{App, Reach, ServerTools, UserNotice},
    memory::memories::embeddings::{
        Embedder, Embedders, GEMINI_EMBEDDING_2, TEXT_EMBEDDING_3_SMALL,
    },
    protocol::{
        ApiError, AppEvent, BotMemoryEdit, CancelRun, Chat, CreateBot, DeviceKind, Event,
        ExistingSessions, GetAgents, GetEvents, GetOnePassword, GetRun, GetSession,
        GetSessionAgents, GetUpdates, Health, HistoryEntry, ImprovementStatus, InviteDevice,
        LinkDevice, ListBots, ListDevices, ListMemories, ListMemoryGraph, ListMemoryImprovements,
        ListSecrets, ListSessions, MemorySource, MessageBody, Notice, PeekInvite,
        RecallSensitivity, RefreshOnePassword, RemoveDevice, RunEvent, SecretText, SetAgents,
        SetOnePassword, SetRecallSensitivity, StartMemoryImprovement, SteerRunWith, Steered,
        UndoMemoryImprovement, Update, UpdateBot, UpdateMemory,
        client::{Client, Events, Replies},
        follow::{Follow, OnEvent},
        link::{LinkOffer, OFFER_TTL},
    },
    push::Pulse,
    store::{CreateRun, Fact, TestDb},
};
use tokio::{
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
