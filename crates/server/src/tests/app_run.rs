use crate::{
    agent::metering::{CallUsage, Charge, Metered},
    agent::models::ModelChoices,
    app::{App, Draws, Message, ServerTools},
    protocol::{ApprovalDecision, DeviceKind, DeviceQuery, RunEvent},
    store::{Account, StoredBody, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider,
    ModelCapabilities, Provider, ReasoningLevel, Role, StreamEvent, TokenUsage,
};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use strum::VariantArray;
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

/// Says something, then waits forever on its first turn; answers the next
/// once let go, keeping what each was sent.
struct Stalls {
    go: Arc<Semaphore>,
    turns: Mutex<Vec<String>>,
}

#[async_trait]
impl LlmProvider for Stalls {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "memory");
        let first = main && {
            let mut turns = self.turns.lock().expect("the turns are available");
            let sent = request
                .messages
                .iter()
                .map(|message| message.content.as_str());
            turns.push(sent.collect::<Vec<_>>().join("\n"));
            turns.len() == 1
        };
        let go = self.go.clone();
        Box::pin(async_stream::stream! {
            if first {
                yield Ok(StreamEvent::ContentDelta("That disk scan will take".into()));
                std::future::pending::<()>().await;
            }

            if main {
                let _permit = go.acquire().await;
            }
            yield Ok(StreamEvent::ContentDelta(if main { "Okay." } else { "{}" }.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

#[tokio::test]
async fn a_stopped_turn_keeps_what_it_said() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let go = Arc::new(Semaphore::new(0));
    let provider = Arc::new(Stalls {
        go: go.clone(),
        turns: Mutex::new(Vec::new()),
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
    let crate::store::CreateRun::Created(run) =
        app.submit(&user, message(chat)).await.expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).expect("the run is live");
    let mut events = live.subscribe(0);
    timeout(Duration::from_secs(30), async {
        let mut backlog = std::mem::take(&mut events.backlog).into_iter();

        loop {
            let event = match backlog.next() {
                Some(event) => event,
                None => events.live.recv().await.expect("the run streams"),
            };

            if matches!(event.event, RunEvent::TextDelta { .. }) {
                break;
            }
        }
    })
    .await
    .expect("the model starts to answer");
    app.cancel(&run.id).await;

    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    let said = kept.iter().any(|message| {
        matches!(&message.body, StoredBody::Assistant { content }
            if *content == format!("That disk scan will take\n\n{}", super::STOPPED))
    });
    assert!(said, "the stopped reply is kept: {kept:?}");

    let crate::store::CreateRun::Created(run) =
        app.submit(&user, message(chat)).await.expect("submitted")
    else {
        panic!("the second run was not created");
    };
    let live = app.live(&run.id).expect("the run is live");
    go.add_permits(1);
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the second run finishes");
    let turns = provider.turns.lock().expect("the turns are available");
    assert!(
        turns
            .get(1)
            .is_some_and(|sent| sent.contains("That disk scan will take")),
        "the next turn reads the stopped one"
    );
}

#[tokio::test]
async fn a_chat_stuck_in_the_database_holds_up_no_other() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Stalls {
        go: Arc::new(Semaphore::new(0)),
        turns: Mutex::new(Vec::new()),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store.clone(),
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let (stuck, other) = (Uuid::new_v4(), Uuid::new_v4());
    // Whoever makes this chat waits for the transaction to end.
    let mut holding = store.pool().begin().await.expect("a transaction");
    sqlx::query("INSERT INTO chats (id, kind) VALUES ($1, 'session')")
        .bind(stuck)
        .execute(&mut *holding)
        .await
        .expect("the chat is held");
    let waiting = tokio::spawn({
        let (app, user) = (app.clone(), user.clone());
        async move { app.submit(&user, message(stuck)).await }
    });
    timeout(
        Duration::from_secs(5),
        app.runs.subscribe().wait_for(|runs| runs.len() == 1),
    )
    .await
    .expect("the stuck run is live before it is saved")
    .expect("the app is there");

    timeout(Duration::from_secs(5), async {
        let crate::store::CreateRun::Created(run) =
            app.submit(&user, message(other)).await.expect("submitted")
        else {
            panic!("the run was not created");
        };
        app.cancel(&run.id).await;
        assert!(app.live(&run.id).is_none(), "the other run is stopped");
    })
    .await
    .expect("the other chat does not wait for the stuck one");
    assert!(!waiting.is_finished());

    holding.rollback().await.expect("let go");
    let crate::store::CreateRun::Created(run) = timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the stuck chat goes on")
        .expect("no panic")
        .expect("submitted")
    else {
        panic!("the stuck run was not created");
    };
    app.cancel(&run.id).await;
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
async fn a_chat_thinks_at_every_level_and_keeps_it() {
    let db = TestDb::new().await.expect("a test database");
    let alice = Account {
        id: "alice".into(),
        external_id: "alice".into(),
    };
    let provider = Arc::new(Thinks::default());
    let app = app_on(db.store().await.expect("a store"), provider.clone()).await;
    let user = app.user_for(&alice);

    for &level in ReasoningLevel::VARIANTS {
        let chat = Uuid::new_v4();
        let asked = Message {
            thinking: Some(level),
            ..message(chat)
        };
        let crate::store::CreateRun::Created(run) =
            app.submit(&user, asked).await.expect("submitted")
        else {
            panic!("the run was not created");
        };

        if let Some(live) = app.live(&run.id) {
            timeout(Duration::from_secs(30), live.done.cancelled())
                .await
                .expect("the turn finishes");
        }

        let kept = shown(&user, chat)
            .await
            .into_iter()
            .find_map(|body| match body {
                StoredBody::User { turn, .. } => turn.auto_thinking,
                _ => None,
            });
        assert_eq!(kept, Some(level));
    }

    let levels = provider.levels.lock().expect("the levels are available");
    assert_eq!(levels.as_slice(), ReasoningLevel::VARIANTS);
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

fn answer(chat: Uuid) -> Message {
    Message {
        message: "allow".into(),
        answer: Some(crate::app::Answer {
            card: "call-add".into(),
            call_id: "call-add".into(),
            decision: crate::protocol::ApprovalDecision::Allow {},
            for_session: false,
        }),
        ..message(chat)
    }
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

#[tokio::test]
async fn an_answer_and_a_message_at_once_close_the_call_once() {
    let db = TestDb::new().await.expect("a test database");
    let (app, user, chat, _model) = waiting_on_a_card(&db).await;
    let instead = Message {
        message: "never mind".into(),
        ..message(chat)
    };

    let (answered, sent) = tokio::join!(
        app.submit_answer(&user, answer(chat), "call-add"),
        app.submit(&user, instead),
    );
    let answered = answered.expect("checked");
    let sent = sent.expect("submitted");

    let won = match (answered, sent) {
        (Some(created @ crate::store::CreateRun::Created(_)), lost) => {
            assert!(
                matches!(lost, crate::store::CreateRun::Conflict),
                "the message meets the answer's run"
            );
            created
        }
        (None | Some(crate::store::CreateRun::Conflict), created) => created,
        _ => panic!("the answer and the message both went through, or neither"),
    };
    finished(&app, won).await;

    assert_eq!(
        results_of(&user, chat, "call-add").await.len(),
        1,
        "the call has one result"
    );
    assert!(open_calls(&user, chat).await.is_empty());
}

/// Runs `code` with `js`, then says it is done; keeps what it read from the script.
struct Scripts {
    code: String,
    /// Lets the script's model call end.
    go: Arc<Semaphore>,
    calls: Mutex<usize>,
}

#[async_trait]
impl LlmProvider for Scripts {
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
        let (go, code) = (self.go.clone(), self.code.clone());
        Box::pin(async_stream::stream! {
            if main {
                // Reported twice, as some providers do.
                for _ in 0..2 {
                    yield Ok(StreamEvent::Usage(TokenUsage {
                        prompt_tokens: 10,
                        completion_tokens: 1,
                        ..TokenUsage::default()
                    }));
                }
            }

            if first {
                let _permit = go.acquire().await;
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-js".into(),
                    name: "js".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"code": code}).to_string(),
                });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
                return;
            }

            yield Ok(StreamEvent::ContentDelta(if main { "Done." } else { "{}" }.into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// Makes a webhook, which asks, and lists the webhooks with what came of it.
const MAKES_WEBHOOK: &str = "const made = await tools.webhook_create({ name: 'Deploys' });
    const listed = await tools.webhook_list();
    const unknown = await tools.webhook_create({
        name: 'Stray', chat_id: '00000000-0000-4000-8000-000000000000',
    });
    return { made: made.ok, listed: listed.output.includes('Deploys'), unknown: unknown.ok };";

/// Tries a listener without its secret, then makes one, which asks, and lists it.
const MAKES_LISTENER: &str = "const routine = await tools.event_routine({
        topic: 'listeners', label: 'Dog', task: 'Tell me about the dog',
    });
    const id = routine.output.match(/`([0-9a-f-]{36})`/)[1];
    const unsaved = await tools.listener_create({
        name: 'Dog', routine: id, source: { tractive: {
            email_secret: 'TRACTIVE_EMAIL', password_secret: 'TRACTIVE_PASSWORD',
            signals: ['low_battery'],
        } },
    });
    const inside = await tools.listener_create({
        name: 'Dog', routine: id,
        source: { http: { url: 'https://10.0.0.1/', format: 'json_lines' } },
    });
    const made = await tools.listener_create({
        name: 'Doors', routine: id,
        source: { http: { url: 'https://stream.example.test/', format: 'json_lines' } },
    });
    const listed = await tools.listener_list();
    return { unsaved: unsaved.output, inside: inside.output, made: made.ok, listed: listed.output };";

/// What came of a script whose card was answered.
struct Answered {
    app: Arc<App>,
    user: Arc<crate::account::user::User>,
    chat: Uuid,
    approval: crate::protocol::Approval,
    /// What the script returned.
    result: String,
    /// The names of the tools the saved turn shows, with whether each went through.
    tools: Vec<(String, bool)>,
    _db: TestDb,
}

/// Runs `code`, answering its card with `decision`.
async fn script_answered(code: &str, decision: ApprovalDecision) -> Answered {
    let db = TestDb::new().await.expect("a test database");
    let provider = Arc::new(Scripts {
        code: code.into(),
        go: Arc::new(Semaphore::new(1)),
        calls: Mutex::new(0),
    });
    let app = app_on(db.store().await.expect("a store"), provider.clone()).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let crate::store::CreateRun::Created(run) =
        app.submit(&user, message(chat)).await.expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).expect("the run is live");
    let mut events = live.subscribe(0);
    let (card, approval) = timeout(Duration::from_secs(30), async {
        let mut backlog = std::mem::take(&mut events.backlog).into_iter();

        loop {
            let event = match backlog.next() {
                Some(event) => event,
                None => events.live.recv().await.expect("the run streams"),
            };

            if let RunEvent::DeviceQuery { query_id, query } = event.event {
                let DeviceQuery::Approve { approval } = query else {
                    panic!("the script asks for an approval");
                };
                break (query_id, approval);
            }
        }
    })
    .await
    .expect("the script asks");
    assert!(
        card.starts_with("call-js::"),
        "released apps let a turn go on only from such an id: {card}"
    );

    let answered = app
        .answer_agent_call("bob", &card, decision, false)
        .is_none();
    assert!(answered, "another user cannot answer");
    app.answer_agent_call(user.id(), &card, decision, false)
        .expect("the script waits for the answer");
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run finishes");
    assert_eq!(*provider.calls.lock().expect("the calls"), 2, "one turn");

    let results = results_of(&user, chat, "call-js").await;
    let tools = shown(&user, chat)
        .await
        .into_iter()
        .filter_map(|body| match body {
            StoredBody::Tool { name, success, .. } => Some((name, success)),
            _ => None,
        })
        .collect();

    Answered {
        app,
        user,
        chat,
        approval,
        result: results.join("\n"),
        tools,
        _db: db,
    }
}

#[tokio::test]
async fn a_script_waits_for_the_user_and_goes_on_with_the_answer() {
    let (allowed, denied) = tokio::join!(
        script_answered(MAKES_WEBHOOK, ApprovalDecision::Allow {}),
        script_answered(MAKES_WEBHOOK, ApprovalDecision::Deny {}),
    );

    let fields = &allowed.approval.fields;
    assert!(
        fields
            .iter()
            .any(|field| field.label == "Delivers to" && field.value == "this chat"),
        "the card says where deliveries go: {fields:?}"
    );
    let webhooks = allowed
        .app
        .store
        .list_webhooks(allowed.user.id())
        .await
        .expect("webhooks read");
    assert!(
        webhooks
            .iter()
            .all(|webhook| webhook.chat_id == Some(allowed.chat.to_string())),
        "a webhook delivers to the chat it was made in"
    );

    let Answered { result, tools, .. } = allowed;
    assert!(
        result.contains("\"made\": true")
            && result.contains("\"listed\": true")
            && result.contains("\"unknown\": false"),
        "{result}"
    );
    let shown = |created| {
        [
            ("js", true),
            ("webhook_create", created),
            ("webhook_list", true),
            ("webhook_create", false),
        ]
        .map(|(name, success)| (name.to_owned(), success))
    };
    assert_eq!(tools, shown(true));

    let Answered { result, tools, .. } = denied;
    assert!(
        result.contains("\"made\": false") && result.contains("\"listed\": false"),
        "{result}"
    );
    assert_eq!(tools, shown(false));
}

#[tokio::test]
async fn a_listener_is_made_off_once_the_user_allows_it() {
    let (allowed, denied) = tokio::join!(
        script_answered(MAKES_LISTENER, ApprovalDecision::Allow {}),
        script_answered(MAKES_LISTENER, ApprovalDecision::Deny {}),
    );

    let field = |label: &str| {
        let fields = &allowed.approval.fields;
        let field = fields.iter().find(|field| field.label == label);
        field.map(|field| field.value.as_str())
    };
    assert_eq!(
        field("Connects to"),
        Some("HTTP stream at stream.example.test")
    );
    assert_eq!(field("Starts the routine"), Some("Dog"));
    assert_eq!(field("Turned"), Some("off"));
    let result = &allowed.result;
    assert!(
        result.contains("no secret named TRACTIVE_EMAIL")
            && result.contains("public host name")
            && result.contains("\"made\": true"),
        "{result}"
    );
    let rows = allowed.user.listeners().await.expect("listeners read");
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].enabled);

    assert!(denied.result.contains("No listeners."), "{}", denied.result);
}

#[tokio::test]
async fn a_script_reads_the_tokens_its_turn_used() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let go = Arc::new(Semaphore::new(0));
    let provider = Arc::new(Scripts {
        code: "const used = JSON.parse((await tools.token_usage()).output);
            return `${used.turn.input_tokens} in, ${used.turn.output_tokens} out`;"
            .into(),
        go: go.clone(),
        calls: Mutex::new(0),
    });
    let app = app_on(store.clone(), provider).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let created = app.submit(&user, message(chat)).await.expect("submitted");
    let crate::store::CreateRun::Created(run) = &created else {
        panic!("the run was not created");
    };
    // What the turn's earlier model call used, before the script reads it.
    let call = CallUsage {
        model: "openai:test".into(),
        tokens: TokenUsage {
            prompt_tokens: 1200,
            completion_tokens: 34,
            ..TokenUsage::default()
        },
        cost: 0.01,
        charge: None,
        job: None,
        agent: None,
    };
    store
        .add_chat_usage(user.id(), &Charge::turn(chat, &run.id), &call)
        .await
        .expect("usage saved");
    go.add_permits(1);
    finished(&app, created).await;

    let results = results_of(&user, chat, "call-js").await.join("\n");
    assert!(results.contains("1200 in, 34 out"), "{results}");
}

#[tokio::test]
async fn a_turn_counts_the_tokens_of_the_agents_its_scripts_start() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Scripts {
        code: "const agent = await tools.spawn_agent({ title: 'Count', task: 'Count to one' });
            return agent.output;"
            .into(),
        go: Arc::new(Semaphore::new(1)),
        calls: Mutex::new(0),
    });
    let metered = Metered::new(provider, store.clone()).await;
    let app = app_on(store.clone(), Arc::new(metered)).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let created = app.submit(&user, message(chat)).await.expect("submitted");
    let crate::store::CreateRun::Created(run) = &created else {
        panic!("the run was not created");
    };
    let run = run.id.clone();
    finished(&app, created).await;

    let results = results_of(&user, chat, "call-js").await.join("\n");
    assert!(results.contains("Done."), "{results}");
    // Usage is saved beside the run, so it may come just after it.
    let used = timeout(Duration::from_secs(4), async {
        loop {
            let used = store.turn_usage(chat, &run).await.expect("usage read");

            if let Some(used) = used.filter(|used| used.calls >= 3) {
                break used;
            }

            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the turn's two calls and the agent's one are counted");
    assert_eq!((used.calls, used.input_tokens), (3, 30));
}
