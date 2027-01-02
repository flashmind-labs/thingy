use crate::{
    agent::models::ModelChoices,
    app::{App, Draws, Message, ServerTools},
    protocol::DeviceKind,
    store::{Account, StoredBody, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider,
    ModelCapabilities, Provider, ReasoningLevel, Role, StreamEvent,
};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};
use uuid::Uuid;

fn message(session_id: Uuid) -> Message {
    Message {
        mentions: Vec::new(),
        session_id,
        request_id: Uuid::new_v4(),
        message: "Halloween events today in Tokyo".into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        voice: None,
        spoken: false,
        screen: None,
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Desktop {},
        platform: None,
        draws: Draws {
            sources: true,
            ..Draws::default()
        },
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
    }
}

/// Answers each turn once let go, keeping what each was sent.
struct Answers {
    go: Arc<Semaphore>,
    turns: Mutex<Vec<String>>,
}

#[async_trait]
impl LlmProvider for Answers {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");

        if main {
            let sent = request
                .messages
                .iter()
                .map(|message| message.content.as_str());
            self.turns
                .lock()
                .expect("the turns are available")
                .push(sent.collect::<Vec<_>>().join("\n"));
        }

        let go = self.go.clone();
        Box::pin(async_stream::stream! {
            if main {
                let _permit = go.acquire().await;
            }
            yield Ok(StreamEvent::ContentDelta(if main { "Done." } else { "{}" }.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

async fn app_on(store: crate::store::Store, provider: Arc<dyn LlmProvider>) -> Arc<App> {
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    App::new(
        store,
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    )
}

/// Answers at once, keeping how long each main turn was asked to think.
#[derive(Default)]
struct Thinks {
    levels: Mutex<Vec<ReasoningLevel>>,
    models: Mutex<Vec<String>>,
}

#[async_trait]
impl LlmProvider for Thinks {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    async fn capabilities(&self, _model: &flashmind::types::Model) -> ModelCapabilities {
        ModelCapabilities {
            reasoning: true,
            ..ModelCapabilities::default()
        }
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");

        if main {
            let mut levels = self.levels.lock().expect("the levels are available");
            levels.push(request.reasoning);
            let mut models = self.models.lock().expect("the models are available");
            models.push(request.model.to_string());
        }

        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta(if main { "Okay." } else { "{}" }.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// Where `Crashes` leaves its turn hanging, as a server that died there would.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HangsAt {
    /// The model runs one `js` call, then the next model call never answers.
    AfterTool,
}

/// A model that stops answering where `hangs` says; `asked` counts its main calls.
struct Crashes {
    hangs: HangsAt,
    asked: Arc<Semaphore>,
    calls: Mutex<usize>,
}

impl Crashes {
    fn new(hangs: HangsAt) -> Arc<Self> {
        Arc::new(Self {
            hangs,
            asked: Arc::new(Semaphore::new(0)),
            calls: Mutex::new(0),
        })
    }
}

#[async_trait]
impl LlmProvider for Crashes {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");
        let call = main.then(|| {
            let mut calls = self.calls.lock().expect("the calls are available");
            *calls += 1;
            *calls
        });
        let (hangs, asked) = (self.hangs, self.asked.clone());
        Box::pin(async_stream::stream! {
            let Some(call) = call else {
                yield Ok(StreamEvent::ContentDelta("{}".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
                return;
            };
            asked.add_permits(1);

            match (hangs, call) {
                (HangsAt::AfterTool, 1) => {
                    yield Ok(StreamEvent::ToolCallStart {
                        index: 0,
                        id: "call-js".into(),
                        name: "js".into(),
                    });
                    yield Ok(StreamEvent::ToolCallDelta {
                        index: 0,
                        arguments: json!({"code": "return 6 * 7;"}).to_string(),
                    });
                    yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                }
                _ => std::future::pending::<()>().await,
            }
        })
    }
}

/// Starts a turn on a server that then dies at `hangs`, and recovers on the
/// next server over the same database. Returns that server's user and chat.
async fn crash_at(
    db: &TestDb,
    hangs: HangsAt,
    calls: u32,
) -> (Arc<App>, Arc<crate::account::user::User>, Uuid, String) {
    let alice = Account {
        id: "alice".into(),
        external_id: "alice".into(),
    };
    let provider = Crashes::new(hangs);
    let before = app_on(db.store().await.expect("a store"), provider.clone()).await;
    let chat = Uuid::new_v4();
    let crate::store::CreateRun::Created(run) = before
        .submit(&before.user_for(&alice), message(chat))
        .await
        .expect("submitted")
    else {
        panic!("the run was not created");
    };
    timeout(Duration::from_secs(30), provider.asked.acquire_many(calls))
        .await
        .expect("the model is asked")
        .expect("the permits")
        .forget();
    // The old server's task stays hung: nothing it does reaches the
    // database again, as when the process died.
    std::mem::forget(before);

    let after = app_on(
        db.store().await.expect("a store"),
        Arc::new(Thinks::default()),
    )
    .await;
    after.recover().await.expect("recovered");
    after.recover().await.expect("recovered twice");
    let user = after.user_for(&alice);
    (after, user, chat, run.id)
}

/// The user's prompt, the steps and the note of the turn `chat` holds.
async fn shown(user: &crate::account::user::User, chat: Uuid) -> Vec<StoredBody> {
    user.session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's")
        .into_iter()
        .map(|message| message.body)
        .collect()
}

#[tokio::test]
async fn a_turn_the_server_died_in_is_picked_up_from_its_finished_steps() {
    let db = TestDb::new().await.expect("a test database");
    let (_dead, user, chat, _run) = crash_at(&db, HangsAt::AfterTool, 2).await;
    let answers = Arc::new(Answers {
        go: Arc::new(Semaphore::new(100)),
        turns: Mutex::new(Vec::new()),
    });
    let after = app_on(db.store().await.expect("a store"), answers.clone()).await;

    let resumed = after.resume_cut_off().await.expect("cut off runs read");
    let [resumed] = resumed.as_slice() else {
        panic!("one run is picked up: {resumed:?}");
    };

    if let Some(live) = after.live(&resumed.id) {
        timeout(Duration::from_secs(30), live.done.cancelled())
            .await
            .expect("the pick-up finishes");
    }

    let ended = user
        .run(&resumed.id)
        .await
        .expect("run read")
        .expect("the run");
    assert_eq!(ended.status, "completed");
    let turns = answers
        .turns
        .lock()
        .expect("the turns are available")
        .clone();
    let [sent] = turns.as_slice() else {
        panic!("one turn ran: {turns:?}");
    };
    assert!(
        sent.contains("42") && sent.contains(super::RESUMED),
        "the pick-up reads the finished call: {sent}"
    );
    let prompts = shown(&user, chat)
        .await
        .iter()
        .filter(|body| matches!(body, StoredBody::User { .. }))
        .count();
    assert_eq!(prompts, 1, "the pick-up adds no prompt");
}

/// Adds an MCP server when asked to, which asks the user first; to anything else it says
/// "Okay.". It keeps what each of its requests sent.
struct AddsServer {
    seen: Mutex<Vec<Vec<(Role, String)>>>,
}

/// The server it adds: nothing listens there.
const NO_SERVER: &str = "http://127.0.0.1:1/mcp";

#[async_trait]
impl LlmProvider for AddsServer {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "mcp_add");
        let asked = request
            .messages
            .last()
            .is_some_and(|message| message.role == Role::User && message.content == "add it");

        if main {
            let sent = request
                .messages
                .iter()
                .map(|message| (message.role, message.content.clone()))
                .collect();
            self.seen.lock().expect("the model is available").push(sent);
        }

        Box::pin(async_stream::stream! {
            if main && asked {
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-add".into(),
                    name: "mcp_add".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"name": "notes", "url": NO_SERVER}).to_string(),
                });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                yield Ok(StreamEvent::ContentDelta(if main { "Okay." } else { "{}" }.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

/// An app whose model is `AddsServer`, with alice's chat stopped on the card that asks to add
/// a server.
async fn waiting_on_a_card(
    db: &TestDb,
) -> (
    Arc<App>,
    Arc<crate::account::user::User>,
    Uuid,
    Arc<AddsServer>,
) {
    let _ = thingy_proto::https::crypto_provider().install_default();
    let store = db.store().await.expect("a store");
    let provider = Arc::new(AddsServer {
        seen: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider.clone(),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let asked = Message {
        message: "add it".into(),
        ..message(chat)
    };
    finished(&app, app.submit(&user, asked).await.expect("submitted")).await;

    let open = open_calls(&user, chat).await;
    assert_eq!(open, ["call-add"], "the chat waits on the card");
    (app, user, chat, provider)
}

/// Waits for `created`'s run to be saved and gone.
async fn finished(app: &App, created: crate::store::CreateRun) {
    let crate::store::CreateRun::Created(run) = created else {
        panic!("the run was not created");
    };
    let Some(live) = app.live(&run.id) else {
        return;
    };
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");
}

async fn open_calls(user: &crate::account::user::User, chat: Uuid) -> Vec<String> {
    let context = user
        .context(chat)
        .await
        .expect("context read")
        .expect("the chat has a context");
    crate::apps::permissions::open_calls(&context.conversation)
        .into_iter()
        .map(|call| call.id)
        .collect()
}

/// The results the chat's context holds for call `id`.
async fn results_of(user: &crate::account::user::User, chat: Uuid, id: &str) -> Vec<String> {
    let context = user
        .context(chat)
        .await
        .expect("context read")
        .expect("the chat has a context");
    context
        .conversation
        .entries()
        .iter()
        .filter_map(|entry| match &entry.kind {
            flashmind::core::EntryKind::Tool { call_id, .. } if call_id == id => {
                Some(entry.content().to_owned())
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_allowed_call_the_server_died_in_is_not_run_again() {
    let db = TestDb::new().await.expect("a test database");
    let (_dead, user, chat, _model) = waiting_on_a_card(&db).await;
    // The answer's run, on a server that died while the allowed call ran.
    let started = user
        .create_run(chat, "req-answer", "allow")
        .await
        .expect("created");
    assert!(matches!(started, crate::store::CreateRun::Created(_)));

    let model = Arc::new(AddsServer {
        seen: Mutex::new(Vec::new()),
    });
    let after = app_on(db.store().await.expect("a store"), model.clone()).await;
    after.recover().await.expect("recovered");
    let resumed = after.resume_cut_off().await.expect("cut off runs read");
    let [resumed] = resumed.as_slice() else {
        panic!("one run is picked up: {resumed:?}");
    };
    finished(&after, crate::store::CreateRun::Created(resumed.clone())).await;

    let results = results_of(&user, chat, "call-add").await;
    let [result] = results.as_slice() else {
        panic!("the call has one result: {results:?}");
    };
    assert!(result.contains("may have partly run"), "{result}");
    assert!(
        !shown(&user, chat)
            .await
            .iter()
            .any(|body| matches!(body, StoredBody::Approval { .. })),
        "the card is gone"
    );
    let seen = model.seen.lock().expect("the model is available").clone();
    assert!(
        seen.iter().flatten().any(|(_, text)| text == result),
        "the model reads that it may have run"
    );
}

/// Writes a `js` call in two pieces, each once let go, then answers.
struct WritesSlowly {
    writing: Arc<Semaphore>,
    go: Arc<Semaphore>,
    calls: Mutex<usize>,
}

#[async_trait]
impl LlmProvider for WritesSlowly {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");
        let first = main && {
            let mut calls = self.calls.lock().expect("the calls are available");
            *calls += 1;
            *calls == 1
        };
        let (writing, go) = (self.writing.clone(), self.go.clone());
        Box::pin(async_stream::stream! {
            if !first {
                yield Ok(StreamEvent::ContentDelta(if main { "Done." } else { "{}" }.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
                return;
            }

            yield Ok(StreamEvent::ToolCallStart {
                index: 0,
                id: "call-js".into(),
                name: "js".into(),
            });
            for piece in [r#"{"code": "return "#, r#"6 * 7;"}"#] {
                writing.add_permits(1);
                go.acquire().await.expect("the semaphore is open").forget();
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: piece.into(),
                });
            }
            yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
        })
    }
}

#[tokio::test]
async fn a_tool_call_written_for_longer_than_the_idle_limit_still_runs() {
    let db = TestDb::new().await.expect("a test database");
    let provider = Arc::new(WritesSlowly {
        writing: Arc::new(Semaphore::new(0)),
        go: Arc::new(Semaphore::new(0)),
        calls: Mutex::new(0),
    });
    let app = app_on(db.store().await.expect("a store"), provider.clone()).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let crate::store::CreateRun::Created(run) = app
        .submit(&user, message(Uuid::new_v4()))
        .await
        .expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).expect("the run is going");

    // Each gap is within the limit; the two together are past it.
    for _ in 0..2 {
        timeout(Duration::from_secs(30), provider.writing.acquire())
            .await
            .expect("the model is writing")
            .expect("the semaphore is open")
            .forget();
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(60)).await;
        // Lets the turn see the clock moved before the next piece is there.
        tokio::time::sleep(Duration::from_millis(1)).await;
        tokio::time::resume();
        provider.go.add_permits(1);
    }

    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");
    let ended = user.run(&run.id).await.expect("run read").expect("the run");
    assert_eq!(ended.status, "completed");
}
