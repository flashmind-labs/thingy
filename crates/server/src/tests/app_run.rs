use super::{PickedIn, failure_on};
use crate::{
    account::user::User,
    agent::{
        models::ModelChoices,
        provider::{
            CHATGPT_NOT_CONNECTED, MultiProvider, OPENROUTER_CHAT_OFF, OPENROUTER_NOT_CONNECTED,
        },
    },
    app::{App, Draws, Message, ServerTools},
    protocol::{DeviceKind, RunEvent, WebSource},
    store::{Account, CreateRun, StoredBody, TestDb},
    tools::search::SearchTool,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Model,
    ModelCapabilities, Provider, ReasoningLevel, Role, StreamEvent,
};
use futures::StreamExt;
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Semaphore,
    time::{sleep, timeout},
};
use uuid::Uuid;

/// Searches once, then answers; the first search waits for a permit so the test sees the start.
struct Searcher {
    go: Arc<Semaphore>,
}

#[async_trait]
impl LlmProvider for Searcher {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "web_search");
        let after_tool = request
            .messages
            .last()
            .is_some_and(|message| message.role == Role::Tool);
        let go = self.go.clone();
        Box::pin(async_stream::stream! {
            if main && !after_tool {
                let _permit = go.acquire().await;
                yield Ok(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call-1".into(),
                    name: "web_search".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"query": "halloween events tokyo"}).to_string(),
                });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                let reply = if main { "There is a parade in Shibuya." } else { "{}" };
                yield Ok(StreamEvent::ContentDelta(reply.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

/// Answers one search with two results, the second twice.
async fn firecrawl(listener: TcpListener) {
    let (mut stream, _) = listener.accept().await.expect("the search connects");
    let mut data = Vec::new();

    while !data.ends_with(b"}") {
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).await.expect("the request reads");
        assert!(n > 0, "the request ended early");
        data.extend_from_slice(&buf[..n]);
    }

    let body = json!({"success": true, "data": {"web": [
        {"url": "https://www.tokyocheapo.com/events/halloween/", "title": "Halloween in Tokyo"},
        {"url": "https://www.gaijinpot.com/halloween", "title": "Shibuya Halloween"},
        {"url": "https://www.gaijinpot.com/halloween#map", "title": "Again"},
    ]}})
    .to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(reply.as_bytes())
        .await
        .expect("the reply writes");
}

fn message(session_id: Uuid) -> Message {
    Message {
        session_id,
        request_id: Uuid::new_v4(),
        message: "Halloween events today in Tokyo".into(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        forget_prior: false,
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
        resumed: false,
        untrusted: false,
    }
}

#[tokio::test]
async fn a_reply_keeps_the_sources_of_its_web_searches() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}/v2/search", listener.local_addr().expect("bound"));
    let server = tokio::spawn(firecrawl(listener));
    let go = Arc::new(Semaphore::new(0));
    let provider = Arc::new(Searcher { go: go.clone() });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let tools = ServerTools {
        search: Some(Arc::new(SearchTool::at(endpoint).expect("a search tool"))),
        ..ServerTools::default()
    };
    let app = App::new(
        store,
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        tools,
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
    let live = app
        .live(&run.id)
        .await
        .expect("the run waits for the model");
    let mut events = live.subscribe(0);
    go.add_permits(1);

    let streamed = timeout(Duration::from_secs(30), async {
        let mut streamed = None;
        let mut backlog = std::mem::take(&mut events.backlog).into_iter();

        loop {
            let event = match backlog.next() {
                Some(event) => event,
                None => events.live.recv().await.expect("the run streams"),
            };

            match event.event {
                RunEvent::Sources { sources } => streamed = Some(sources),
                RunEvent::RunFinished { .. } => return streamed,
                _ => {}
            }
        }
    })
    .await
    .expect("the run finishes");
    server.await.expect("the search was answered");

    let expected = vec![
        WebSource {
            url: "https://www.tokyocheapo.com/events/halloween/".into(),
            title: "Halloween in Tokyo".into(),
        },
        WebSource {
            url: "https://www.gaijinpot.com/halloween".into(),
            title: "Shibuya Halloween".into(),
        },
    ];
    assert_eq!(streamed.as_ref(), Some(&expected));

    let kept = user
        .session_sources(chat)
        .await
        .expect("sources read")
        .expect("the chat is alice's");
    assert_eq!(kept.len(), 1, "one turn used the web");
    assert_eq!(kept[0].sources, expected);
    let history = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    let asked = history.first().expect("the prompt is kept");
    assert_eq!(kept[0].message, asked.timestamp());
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
    let live = app.live(&run.id).await.expect("the run is live");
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
    let live = app.live(&run.id).await.expect("the run is live");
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
async fn a_prompt_stopped_at_once_stays_in_the_chat() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Stalls {
        go: Arc::new(Semaphore::new(0)),
        turns: Mutex::new(Vec::new()),
    });
    let app = app_on(store, provider).await;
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
    let live = app.live(&run.id).await.expect("the run is live");
    app.cancel(&run.id).await;
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run stops");

    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    assert!(
        matches!(kept.first().map(|message| &message.body), Some(StoredBody::User { content, .. }) if content == "Halloween events today in Tokyo"),
        "the prompt stays: {kept:?}"
    );
    assert!(
        matches!(kept.last().map(|message| &message.body), Some(StoredBody::Assistant { content }) if content.ends_with(super::STOPPED)),
        "it says it was stopped: {kept:?}"
    );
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

#[tokio::test]
async fn a_draining_server_refuses_new_runs_and_waits_for_running_ones() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let go = Arc::new(Semaphore::new(0));
    let provider = Arc::new(Answers {
        go: go.clone(),
        turns: Mutex::new(Vec::new()),
    });
    let app = app_on(store, provider).await;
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

    let draining = tokio::spawn({
        let app = app.clone();
        async move { app.drain(Duration::from_secs(60)).await }
    });
    timeout(Duration::from_secs(30), async {
        while !app.draining() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the server starts draining");

    let refused = app
        .submit(&user, message(Uuid::new_v4()))
        .await
        .expect("submitted");
    assert!(
        matches!(refused, crate::store::CreateRun::Restarting),
        "a new run waits for the next server"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !draining.is_finished(),
        "the drain waits for the running turn"
    );

    go.add_permits(100);
    timeout(Duration::from_secs(30), draining)
        .await
        .expect("the drain ends once the turn does")
        .expect("the drain does not panic");
    let ended = user.run(&run.id).await.expect("run read").expect("the run");
    assert_eq!(ended.status, "completed", "the running turn finished");
}

#[tokio::test]
async fn a_turn_a_restart_cut_off_is_picked_up_once() {
    let db = TestDb::new().await.expect("a test database");
    let alice = Account {
        id: "alice".into(),
        external_id: "alice".into(),
    };
    let stalls = Arc::new(Stalls {
        go: Arc::new(Semaphore::new(0)),
        turns: Mutex::new(Vec::new()),
    });
    let before = app_on(db.store().await.expect("a store"), stalls).await;
    let user = before.user_for(&alice);
    let chat = Uuid::new_v4();
    let crate::store::CreateRun::Created(run) = before
        .submit(&user, message(chat))
        .await
        .expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = before.live(&run.id).await.expect("the run is live");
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
    before.shutdown().await;
    let cut = user.run(&run.id).await.expect("run read").expect("the run");
    assert_eq!(cut.status, "interrupted");

    // The next server, on the same database.
    let answers = Arc::new(Answers {
        go: Arc::new(Semaphore::new(100)),
        turns: Mutex::new(Vec::new()),
    });
    let after = app_on(db.store().await.expect("a store"), answers.clone()).await;
    let resumed = after.resume_cut_off().await.expect("cut off runs read");
    let [resumed] = resumed.as_slice() else {
        panic!("one run is picked up: {resumed:?}");
    };
    assert_eq!(resumed.session_id, chat.to_string());
    let live = after.live(&resumed.id).await.expect("the pick-up is live");
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the pick-up finishes");

    let again = after.resume_cut_off().await.expect("cut off runs read");
    assert!(again.is_empty(), "a run is picked up only once");

    let turns = answers
        .turns
        .lock()
        .expect("the turns are available")
        .clone();
    let [sent] = turns.as_slice() else {
        panic!("one turn ran: {turns:?}");
    };
    assert!(
        sent.contains("That disk scan will take") && sent.contains(super::RESUMED),
        "the pick-up carries on from the saved turn: {sent}"
    );
    let user = after.user_for(&alice);
    let kept = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's");
    let prompts = kept
        .iter()
        .filter(|message| matches!(message.body, StoredBody::User { .. }))
        .count();
    assert_eq!(prompts, 1, "the pick-up adds no prompt: {kept:?}");
    let finished = user
        .run(&resumed.id)
        .await
        .expect("run read")
        .expect("the run");
    assert_eq!(finished.status, "completed");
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

/// Runs `message` to its end on `app` and returns its events.
async fn run_to_end(
    app: &Arc<App>,
    user: &Arc<crate::account::user::User>,
    message: Message,
) -> Vec<RunEvent> {
    let crate::store::CreateRun::Created(run) = app.submit(user, message).await.expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run stops");
    live.subscribe(0)
        .backlog
        .into_iter()
        .map(|event| event.event)
        .collect()
}

#[tokio::test]
async fn switching_models_across_turns_runs_each_turn_on_its_model() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Thinks::default());
    let app = app_on(store, provider.clone()).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();

    let first: flashmind::types::Model = "openrouter:anthropic/claude-sonnet-5.6".parse().unwrap();
    let second: flashmind::types::Model = "openrouter:openai/gpt-6.3-astra".parse().unwrap();

    let _ = run_to_end(
        &app,
        &user,
        Message {
            model: Some(first.clone()),
            thinking: Some(ReasoningLevel::Medium),
            ..message(chat)
        },
    )
    .await;
    let _ = run_to_end(
        &app,
        &user,
        Message {
            model: Some(second.clone()),
            thinking: Some(ReasoningLevel::High),
            ..message(chat)
        },
    )
    .await;
    let _ = run_to_end(&app, &user, message(chat)).await;

    let models = provider
        .models
        .lock()
        .expect("the models are available")
        .clone();
    assert_eq!(
        models,
        vec![
            first.to_string(),
            second.to_string(),
            app.model_for(crate::app::TurnKind::Chat).to_string(),
        ]
    );
    let levels = provider
        .levels
        .lock()
        .expect("the levels are available")
        .clone();
    assert_eq!(
        levels,
        vec![
            ReasoningLevel::Medium,
            ReasoningLevel::High,
            app.thinking_for(crate::app::TurnKind::Chat),
        ]
    );
}

/// Where `Crashes` leaves its turn hanging, as a server that died there would.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HangsAt {
    /// The first model call never answers.
    FirstCall,
    /// The model runs one `js` call, then the next model call never answers.
    AfterTool,
    /// The first model call fails.
    FailsFirst,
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
                (HangsAt::FailsFirst, _) => {
                    yield Err(anyhow::anyhow!("LLM provider stream error (503): unavailable"));
                }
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

fn says(body: &StoredBody, what: &str) -> bool {
    match body {
        StoredBody::User { content, .. } | StoredBody::Assistant { content } => {
            content.contains(what)
        }
        StoredBody::Tool { name, output, .. } => name == what || output.contains(what),
        _ => false,
    }
}

#[tokio::test]
async fn a_turn_the_server_died_in_keeps_its_prompt_and_finished_steps() {
    let db = TestDb::new().await.expect("a test database");
    let (_app, user, chat, run) = crash_at(&db, HangsAt::AfterTool, 2).await;

    let ended = user.run(&run).await.expect("run read").expect("the run");
    assert_eq!(ended.status, "interrupted");
    let shown = shown(&user, chat).await;
    let [asked, tool, note] = shown.as_slice() else {
        panic!("the prompt, its call and a note: {shown:?}");
    };
    assert!(
        matches!(asked, StoredBody::User { content, .. } if content == "Halloween events today in Tokyo"),
        "{asked:?}"
    );
    assert!(says(tool, "js") && says(tool, "42"), "{tool:?}");
    assert!(says(note, "Cut off by a server restart"), "{note:?}");
    assert!(
        user.sessions()
            .await
            .expect("sessions read")
            .iter()
            .any(|session| session.id == chat.to_string()),
        "the chat stays listed"
    );

    let context = user
        .context(chat)
        .await
        .expect("context read")
        .expect("the chat has a context")
        .conversation;
    assert!(
        context
            .entries()
            .iter()
            .any(|entry| entry.content().contains("42")),
        "the model sees the call's result next turn"
    );
}

#[tokio::test]
async fn a_turn_the_server_died_in_before_the_model_answered_keeps_its_prompt() {
    let db = TestDb::new().await.expect("a test database");
    let (_app, user, chat, run) = crash_at(&db, HangsAt::FirstCall, 1).await;

    let ended = user.run(&run).await.expect("run read").expect("the run");
    assert_eq!(ended.status, "interrupted");
    let shown = shown(&user, chat).await;
    let [asked, note] = shown.as_slice() else {
        panic!("the prompt and a note: {shown:?}");
    };
    assert!(says(asked, "Halloween events today in Tokyo"), "{asked:?}");
    assert!(says(note, "Cut off by a server restart"), "{note:?}");

    // Retry drops the turn by its time: the model's copy goes with it.
    let at = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("the chat is alice's")[0]
        .timestamp();
    let deleted = user
        .delete_turn(chat, at, crate::store::TurnsToDelete::One)
        .await
        .expect("turn deleted");
    assert_eq!(deleted, crate::store::DeletedTurn::Deleted);
    let context = user
        .context(chat)
        .await
        .expect("context read")
        .expect("the chat has a context")
        .conversation;
    assert!(
        !context.entries().iter().any(|entry| entry.is_user()),
        "no copy of the prompt stays: {:?}",
        context.entries()
    );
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

    if let Some(live) = after.live(&resumed.id).await {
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

#[tokio::test]
async fn a_turn_that_keeps_taking_the_server_down_is_picked_up_three_times() {
    let db = TestDb::new().await.expect("a test database");
    let (_dead, user, chat, _run) = crash_at(&db, HangsAt::FirstCall, 1).await;

    // Each pick-up finishes a call before the server dies again: a crash counts anyway.
    for pickup in 1..=3 {
        let provider = Crashes::new(HangsAt::AfterTool);
        let app = app_on(db.store().await.expect("a store"), provider.clone()).await;
        app.recover().await.expect("recovered");
        let resumed = app.resume_cut_off().await.expect("cut off runs read");
        assert_eq!(resumed.len(), 1, "pick-up {pickup}");
        timeout(Duration::from_secs(30), provider.asked.acquire_many(2))
            .await
            .expect("the model is asked")
            .expect("the permits")
            .forget();
        std::mem::forget(app);
    }

    let last = app_on(
        db.store().await.expect("a store"),
        Arc::new(Thinks::default()),
    )
    .await;
    last.recover().await.expect("recovered");
    let resumed = last.resume_cut_off().await.expect("cut off runs read");
    assert!(resumed.is_empty(), "it is not picked up a fourth time");
    assert!(user.active_run(chat).await.expect("runs read").is_none());
}

/// Marks a run in `chat` cut off by a clean stop, with its turn saved.
async fn cut_cleanly(
    user: &crate::account::user::User,
    run: &crate::protocol::Run,
    reset: bool,
) -> bool {
    user.finish(run, None, crate::store::RunStatus::Interrupted)
        .await
        .expect("finished");
    user.mark_cut_off(run, reset).await.expect("marked")
}

#[tokio::test]
async fn a_pick_up_cut_off_again_is_picked_up_and_progress_starts_its_count_over() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = app_on(store.clone(), Arc::new(Thinks::default())).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let start = |n: usize| {
        let user = user.clone();
        async move {
            let created = user
                .create_run(chat, &format!("req-{n}"), "hi")
                .await
                .expect("created");
            let crate::store::CreateRun::Created(run) = created else {
                panic!("the run was not created");
            };
            run
        }
    };
    let mut run = start(0).await;

    // The third pick-up got a call done, so three more follow it.
    for pickup in 1..=6 {
        assert!(
            cut_cleanly(&user, &run, pickup == 4).await,
            "pick-up {pickup}"
        );
        let cut = store.cut_off().await.expect("cut off runs read");
        let [cut] = cut.as_slice() else {
            panic!("one run waits: {cut:?}");
        };
        run = start(pickup).await;
        store.picked_up(cut, &run).await.expect("recorded");
        assert!(store.cut_off().await.expect("read").is_empty());
    }

    assert!(!cut_cleanly(&user, &run, false).await);
    assert!(store.cut_off().await.expect("read").is_empty());
}

#[tokio::test]
async fn a_cut_off_turn_its_chat_went_on_from_is_not_picked_up() {
    let db = TestDb::new().await.expect("a test database");
    let (app, user, chat, _run) = crash_at(&db, HangsAt::FirstCall, 1).await;

    run_to_end(&app, &user, message(chat)).await;

    let resumed = app.resume_cut_off().await.expect("cut off runs read");
    assert!(resumed.is_empty(), "{resumed:?}");
}

#[tokio::test]
async fn a_routine_the_server_died_in_is_not_picked_up() {
    let db = TestDb::new().await.expect("a test database");
    let app = app_on(
        db.store().await.expect("a store"),
        Arc::new(Thinks::default()),
    )
    .await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });

    let routine = user
        .create_scheduled_run_for_bot(Uuid::new_v4(), "req-1", "brief me", "Brief", None)
        .await
        .expect("created");
    let event = user
        .create_event_run_for_bot(Uuid::new_v4(), "req-2", "new mail", None)
        .await
        .expect("created");
    assert!(matches!(routine, crate::store::CreateRun::Created(_)));
    assert!(matches!(event, crate::store::CreateRun::Created(_)));

    app.recover().await.expect("recovered");
    let resumed = app.resume_cut_off().await.expect("cut off runs read");
    assert!(resumed.is_empty(), "{resumed:?}");
}

#[tokio::test]
async fn a_prompt_whose_first_model_call_fails_is_kept() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Crashes::new(HangsAt::FailsFirst);
    let app = app_on(store, provider).await;
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    run_to_end(&app, &user, message(chat)).await;

    let shown = shown(&user, chat).await;
    assert!(
        shown
            .first()
            .is_some_and(|asked| says(asked, "Halloween events today in Tokyo")),
        "the prompt is kept: {shown:?}"
    );
}

/// Adds an MCP server when asked to, which asks the user first; to anything else it says
/// "Okay.". It keeps what each of its requests sent.
struct AddsServer {
    seen: Mutex<Vec<Vec<(Role, String)>>>,
}

#[async_trait]
impl LlmProvider for AddsServer {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request
            .tools
            .iter()
            .any(|tool| tool.name == "add_mcp_server");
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
                    name: "add_mcp_server".into(),
                });
                yield Ok(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments: json!({"name": "notes", "url": "http://127.0.0.1:1/mcp"}).to_string(),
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
    let _ = rustls::crypto::ring::default_provider().install_default();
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
    let Some(live) = app.live(&run.id).await else {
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
            call_id: "call-add".into(),
            decision: crate::protocol::ApprovalDecision::Allow {},
            for_session: false,
        }),
        ..message(chat)
    }
}

#[tokio::test]
async fn a_message_sent_while_a_card_waits_denies_its_call_and_goes_on() {
    let db = TestDb::new().await.expect("a test database");
    let (app, user, chat, model) = waiting_on_a_card(&db).await;

    let instead = Message {
        message: "never mind, what time is it?".into(),
        ..message(chat)
    };
    finished(&app, app.submit(&user, instead).await.expect("submitted")).await;

    assert!(open_calls(&user, chat).await.is_empty());
    assert_eq!(
        results_of(&user, chat, "call-add").await,
        [crate::apps::permissions::SKIPPED]
    );
    // The model read the denial, then the new message, and replied.
    let seen = model.seen.lock().expect("the model is available").clone();
    let last = seen.last().expect("the model was asked again");
    let denied = last
        .iter()
        .position(|(role, text)| *role == Role::Tool && text == crate::apps::permissions::SKIPPED)
        .expect("the model read the denial");
    let asked = last
        .iter()
        .rposition(|(role, _)| *role == Role::User)
        .expect("the model read a message");
    assert!(denied < asked, "the denial comes before the new message");
    assert_eq!(last[asked].1, "never mind, what time is it?");
    // The card is gone from the chat.
    assert!(
        !shown(&user, chat)
            .await
            .iter()
            .any(|body| matches!(body, StoredBody::Approval { .. }))
    );
    // An answer that comes later finds nothing waiting.
    assert!(
        app.submit_answer(&user, answer(chat), "call-add")
            .await
            .expect("checked")
            .is_none()
    );
}

#[tokio::test]
async fn an_allowed_call_the_server_died_in_is_not_run_again() {
    let db = TestDb::new().await.expect("a test database");
    let (_dead, user, chat, _model) = waiting_on_a_card(&db).await;
    // The answer's run, on a server that died while the allowed call ran.
    let started = user
        .create_run_for_bot(chat, "req-answer", "allow", None)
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

#[tokio::test]
async fn a_recurring_routine_forgets_prior_chat_context() {
    struct StaticReply;

    #[async_trait]
    impl LlmProvider for StaticReply {
        fn name(&self) -> &str {
            "test"
        }
        fn provider(&self) -> Provider {
            Provider::OpenAi
        }
        fn complete(&self, request: CompletionRequest) -> CompletionStream {
            let reply = if request
                .messages
                .iter()
                .any(|m| m.content.contains("DAY_TWO_EMAIL"))
            {
                "Day two digest"
            } else {
                "Day one digest"
            };
            Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta(reply.into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    let _ = rustls::crypto::ring::default_provider().install_default();
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(StaticReply);
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();
    let cron_id = Uuid::new_v4().to_string();

    for prompt in ["Unread: DAY_ONE_EMAIL", "Unread: DAY_TWO_EMAIL"] {
        let msg = Message {
            message: prompt.into(),
            cron_id: Some(cron_id.clone()),
            scheduled: Some("Evening digest".into()),
            always_sent: true,
            forget_prior: true,
            ..message(chat)
        };
        finished(&app, app.submit(&user, msg).await.expect("submitted")).await;
    }

    let context = user
        .context(chat)
        .await
        .expect("context read")
        .expect("context exists");
    let dumped = serde_json::to_string(&context.conversation).expect("serializes");
    assert!(
        dumped.contains("DAY_TWO_EMAIL"),
        "keeps latest run: {dumped}"
    );
    assert!(
        !dumped.contains("DAY_ONE_EMAIL"),
        "forgets prior run: {dumped}"
    );

    let messages = user
        .session_messages(chat)
        .await
        .expect("messages read")
        .expect("chat belongs to alice");
    let separators: Vec<&str> = messages
        .iter()
        .filter_map(|m| match &m.body {
            StoredBody::Scheduled { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(separators, ["Evening digest", "Evening digest"]);
}

#[tokio::test]
async fn a_routine_run_on_an_existing_chat_shows_live_and_records_its_result_in_context() {
    struct GatedProvider {
        gate: Arc<Semaphore>,
        seen_followup: Arc<Mutex<Option<String>>>,
    }

    #[async_trait]
    impl LlmProvider for GatedProvider {
        fn name(&self) -> &str {
            "test"
        }
        fn provider(&self) -> Provider {
            Provider::OpenAi
        }
        fn complete(&self, request: CompletionRequest) -> CompletionStream {
            let is_routine = request
                .messages
                .iter()
                .any(|m| m.content.contains("INTERNAL_ROUTINE_NOTE"));
            let is_followup = request
                .messages
                .iter()
                .any(|m| m.content.contains("FOLLOWUP_QUESTION"));
            let gate = self.gate.clone();

            if is_followup {
                let joined = request
                    .messages
                    .iter()
                    .map(|m| m.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n---\n");
                *self.seen_followup.lock().unwrap() = Some(joined);
            }

            Box::pin(async_stream::stream! {
                if is_routine {
                    let _permit = gate.acquire().await;
                    yield Ok(StreamEvent::ContentDelta("Build deployed cleanly.".into()));
                } else if is_followup {
                    yield Ok(StreamEvent::ContentDelta("All good.".into()));
                } else {
                    yield Ok(StreamEvent::ContentDelta("Tracking the deploy.".into()));
                }
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    let _ = rustls::crypto::ring::default_provider().install_default();
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let gate = Arc::new(Semaphore::new(0));
    let seen_followup = Arc::new(Mutex::new(None));
    let provider = Arc::new(GatedProvider {
        gate: gate.clone(),
        seen_followup: seen_followup.clone(),
    });
    let model = "openai:test".parse().expect("a model name");
    let models = ModelChoices::resolve(provider.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        provider,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        ServerTools::default(),
        models,
    );
    let user = app.user_for(&Account {
        id: "alice".into(),
        external_id: "alice".into(),
    });
    let chat = Uuid::new_v4();

    // Establish an existing user conversation in the chat.
    let initial = Message {
        message: "Watch the nightly deploy".into(),
        ..message(chat)
    };
    finished(&app, app.submit(&user, initial).await.expect("submitted")).await;

    // Start a repeating routine attached to the same chat while the LLM is gated.
    let mut notices = app.notifications.subscribe();
    let routine = Message {
        message: "INTERNAL_ROUTINE_NOTE: check deploy status".into(),
        cron_id: Some(Uuid::new_v4().to_string()),
        scheduled: Some("Deploy watch".into()),
        always_sent: true,
        forget_prior: true,
        ..message(chat)
    };
    let created = app.submit(&user, routine).await.expect("routine submitted");

    // Immediately while running: active_run carries the label, messages already
    // include the scheduled separator, and a changed notice went out.
    let active = user
        .active_run(chat)
        .await
        .expect("active_run")
        .expect("routine run is active");
    assert_eq!(active.scheduled.as_deref(), Some("Deploy watch"));

    let mid_messages = user
        .session_messages(chat)
        .await
        .expect("messages")
        .expect("chat exists");
    assert!(matches!(
        mid_messages.last().map(|m| &m.body),
        Some(StoredBody::Scheduled { label, .. }) if label == "Deploy watch"
    ));

    let notice = timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("notice arrives")
        .expect("notice received");
    assert!(notice.notice.changed);
    assert_eq!(notice.notice.session_id, chat.to_string());

    // Release the routine and let it finish.
    gate.add_permits(1);
    finished(&app, created).await;

    // Follow-up user turn sees the prior conversation AND the clean routine result summary.
    let followup = Message {
        message: "FOLLOWUP_QUESTION: send an update".into(),
        ..message(chat)
    };
    finished(&app, app.submit(&user, followup).await.expect("followup")).await;

    let seen = seen_followup
        .lock()
        .unwrap()
        .clone()
        .expect("followup reached model");
    assert!(
        seen.contains("Watch the nightly deploy"),
        "keeps prior conversation: {seen}"
    );
    assert!(
        seen.contains("Routine run (Deploy watch), the result:\nBuild deployed cleanly."),
        "includes routine result note: {seen}"
    );
    assert!(
        !seen.contains("INTERNAL_ROUTINE_NOTE"),
        "does not inject raw routine prompt into chat context: {seen}"
    );
}

#[tokio::test]
async fn catch_up_missed_runs_once_and_skips_paused_then_resumed_routines() {
    struct StaticReply;

    #[async_trait]
    impl LlmProvider for StaticReply {
        fn name(&self) -> &str {
            "test"
        }
        fn provider(&self) -> Provider {
            Provider::OpenAi
        }
        fn complete(&self, _request: CompletionRequest) -> CompletionStream {
            Box::pin(async_stream::stream! {
                yield Ok(StreamEvent::ContentDelta("Checked.".into()));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            })
        }
    }

    let _ = rustls::crypto::ring::default_provider().install_default();
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(StaticReply);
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
    user.set_timezone("Europe/Madrid")
        .await
        .expect("timezone saved");

    let missed_id = user
        .create_cron("Morning check", "0 9 * * *", "Check docs")
        .await
        .expect("missed cron created");
    let resumed_id = user
        .create_cron("Resumed check", "0 9 * * *", "Check mail")
        .await
        .expect("resumed cron created");

    let yesterday_utc_nine = chrono::DateTime::parse_from_rfc3339("2026-12-21T09:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let today_nine_thirty_cet = chrono::DateTime::parse_from_rfc3339("2026-12-22T08:30:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let today_nine_twenty_cet = chrono::DateTime::parse_from_rfc3339("2026-12-22T08:20:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);

    sqlx::query("UPDATE crons SET created_at = $2, last_run_at = $2, armed_at = $2 WHERE id = $1")
        .bind(&missed_id)
        .bind(yesterday_utc_nine)
        .execute(store.pool())
        .await
        .expect("missed cron backdated");

    // Simulate a routine that missed 09:00 CET while paused and was resumed at 09:20 CET.
    sqlx::query("UPDATE crons SET created_at = $2, last_run_at = $2, armed_at = $3 WHERE id = $1")
        .bind(&resumed_id)
        .bind(yesterday_utc_nine)
        .bind(today_nine_twenty_cet)
        .execute(store.pool())
        .await
        .expect("resumed cron backdated");

    let started = crate::routines::cron::catch_up_missed(&app, today_nine_thirty_cet).await;
    assert_eq!(started, 1);

    let missed_uuid: Uuid = missed_id.parse().unwrap();
    let resumed_uuid: Uuid = resumed_id.parse().unwrap();
    assert_eq!(
        store
            .cron_job(missed_uuid, None)
            .await
            .unwrap()
            .unwrap()
            .last_run,
        Some(today_nine_thirty_cet)
    );
    assert_eq!(
        store
            .cron_job(resumed_uuid, None)
            .await
            .unwrap()
            .unwrap()
            .last_run,
        Some(yesterday_utc_nine)
    );

    // A second sweep right after must not fire the caught-up routine again.
    let again = crate::routines::cron::catch_up_missed(
        &app,
        today_nine_thirty_cet + chrono::TimeDelta::minutes(5),
    )
    .await;
    assert_eq!(again, 0);
}

/// Says the same line over and over.
struct Repeats;

#[async_trait]
impl LlmProvider for Repeats {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            for _ in 0..2000 {
                yield Ok(StreamEvent::ContentDelta("The same line again and again.\n".into()));
            }
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

#[tokio::test]
async fn a_reply_that_repeats_itself_is_not_cut_off() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(Repeats);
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
    let crate::store::CreateRun::Created(run) = app
        .submit(&user, message(Uuid::new_v4()))
        .await
        .expect("submitted")
    else {
        panic!("the run was not created");
    };
    let live = app.live(&run.id).await.expect("the run is live");
    timeout(Duration::from_secs(30), live.done.cancelled())
        .await
        .expect("the run stops");
    let stopped = live
        .subscribe(0)
        .backlog
        .into_iter()
        .any(|event| matches!(&event.event, RunEvent::Error { .. }));
    assert!(!stopped, "a repeating reply runs to its end");
}

/// Replies once `gate` lets it.
struct GatedReply {
    gate: Arc<Semaphore>,
}

#[async_trait]
impl LlmProvider for GatedReply {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        let gate = self.gate.clone();
        Box::pin(async_stream::stream! {
            let _permit = gate.acquire().await;
            yield Ok(StreamEvent::ContentDelta("Done.".into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// Alice's app with a routine set to run in a chat, whose replies wait for `gate`.
async fn routine_behind(
    gate: Arc<Semaphore>,
) -> (TestDb, Arc<App>, Arc<User>, Uuid, flashmind::cron::CronJob) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let provider = Arc::new(GatedReply { gate });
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
    let id = user
        .create_cron("Check", "0 9 * * *", "Check docs")
        .await
        .expect("routine created");
    let id: Uuid = id.parse().expect("a routine id");
    let chat = Uuid::new_v4();
    let chat = store
        .claim_cron_session(id, chat)
        .await
        .expect("claimed")
        .unwrap_or(chat);
    let job = store
        .cron_job(id, None)
        .await
        .expect("read")
        .expect("there");
    (db, app, user, chat, job)
}

/// Gives a routine's run time to start, and checks that it waits instead.
async fn started_waiting<T>(waiting: &tokio::task::JoinHandle<T>) {
    sleep(Duration::from_millis(500)).await;
    assert!(!waiting.is_finished(), "the routine waits for its chat");
}

#[tokio::test]
async fn a_routine_waits_until_its_busy_chat_is_free() {
    use crate::routines::cron::{Start, run_job};

    let gate = Arc::new(Semaphore::new(0));
    let (_db, app, user, chat, job) = routine_behind(gate.clone()).await;
    let CreateRun::Created(_) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the chat was free");
    };
    let waiting = tokio::spawn({
        let (app, user, job) = (app.clone(), user.clone(), job.clone());
        async move { run_job(&app, &user, &job, Start::Due).await }
    });
    started_waiting(&waiting).await;

    gate.add_permits(1);
    let run = timeout(Duration::from_secs(30), waiting)
        .await
        .expect("the routine starts once the chat is free")
        .expect("no panic")
        .expect("submitted");
    assert!(run.is_some(), "the run is not skipped");
}

#[tokio::test]
async fn a_routine_deleted_while_it_waits_does_not_run() {
    use crate::routines::cron::{Start, run_job};

    let gate = Arc::new(Semaphore::new(0));
    let (_db, app, user, chat, job) = routine_behind(gate.clone()).await;
    let CreateRun::Created(_) = app.submit(&user, message(chat)).await.expect("submitted") else {
        panic!("the chat was free");
    };
    let waiting = tokio::spawn({
        let (app, user, job) = (app.clone(), user.clone(), job.clone());
        async move { run_job(&app, &user, &job, Start::Due).await }
    });
    started_waiting(&waiting).await;

    assert!(
        user.delete_cron(&job.id.to_string())
            .await
            .expect("deleted")
    );
    gate.add_permits(1);
    let run = timeout(Duration::from_secs(30), waiting)
        .await
        .expect("the wait ends")
        .expect("no panic")
        .expect("no error");
    assert!(run.is_none(), "a deleted routine stays quiet");
}

#[tokio::test]
async fn any_number_of_chats_run_at_once() {
    let gate = Arc::new(Semaphore::new(0));
    let (_db, app, user, _chat, _job) = routine_behind(gate.clone()).await;
    let mut runs = Vec::new();

    for at in 0..40 {
        let created = app
            .submit(&user, message(Uuid::new_v4()))
            .await
            .expect("submitted");
        let CreateRun::Created(run) = created else {
            panic!("run {at} was refused");
        };
        runs.push(run);
    }

    assert_eq!(user.active_runs().await.expect("runs").len(), 40);
    gate.add_permits(1);

    for run in runs {
        if let Some(live) = app.live(&run.id).await {
            timeout(Duration::from_secs(30), live.done.cancelled())
                .await
                .expect("every run ends");
        }
    }
}

#[tokio::test]
async fn a_message_may_be_long() {
    let gate = Arc::new(Semaphore::new(1));
    let (_db, app, user, chat, _job) = routine_behind(gate).await;
    let pasted = "a pasted log line\n".repeat(120_000);
    let long = Message {
        message: pasted.clone(),
        ..message(chat)
    };
    finished(&app, app.submit(&user, long).await.expect("submitted")).await;

    let messages = user
        .session_messages(chat)
        .await
        .expect("messages")
        .expect("chat exists");
    assert!(
        messages
            .iter()
            .any(|m| format!("{:?}", m.body).len() >= pasted.len()),
        "the whole message is kept"
    );
}

/// Neither provider is connected, or OpenRouter is kept off chat: the turn's error is the
/// provider's own words, wherever the model was picked.
#[tokio::test]
async fn a_provider_that_is_off_says_what_to_do() {
    let openrouter: Model = "openrouter:openai/gpt-6.3-astra".parse().unwrap();
    let chatgpt: Model = "openai:gpt-6.3-astra".parse().unwrap();
    let nothing = MultiProvider::new(None, None);
    let chat_off = MultiProvider::new(Some(Arc::new(Unused)), None);
    chat_off.set_openrouter_chat(false);

    for (provider, model, expected) in [
        (&chat_off, &openrouter, OPENROUTER_CHAT_OFF),
        (&nothing, &openrouter, OPENROUTER_NOT_CONNECTED),
        (&nothing, &chatgpt, CHATGPT_NOT_CONNECTED),
    ] {
        let error = provider
            .complete(CompletionRequest::new(
                model.clone(),
                vec![flashmind::types::Message::user("hi")],
            ))
            .next()
            .await
            .expect("an answer")
            .expect_err("the provider is off")
            .to_string();

        for picked in [None, Some(PickedIn::Chat), Some(PickedIn::Settings)] {
            assert_eq!(failure_on(&error, model, picked), expected);
        }
    }
}

#[test]
fn a_failed_model_is_named_with_where_it_was_picked() {
    let model: Model = "openrouter:openai/gpt-6.3-astra".parse().unwrap();
    let on = |error, picked| failure_on(error, &model, picked);

    let chat = on("something odd", Some(PickedIn::Chat));
    assert!(chat.starts_with("The model request failed. It ran on "));
    assert!(chat.contains(&model.name().to_string()));
    assert!(chat.contains("this chat's model menu"));
    assert!(on("something odd", Some(PickedIn::Settings)).contains("Settings, Models"));
    assert_eq!(on("something odd", None), "The model request failed.");

    // Running out of credits is not the model's fault.
    let credits = on("OpenRouter API error 402: no credits", Some(PickedIn::Chat));
    assert_eq!(credits, "Out of model credits. Add credits at OpenRouter.");
}

/// An OpenRouter that is connected and must not be reached.
struct Unused;

#[async_trait]
impl LlmProvider for Unused {
    fn name(&self) -> &str {
        "unused"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        panic!("OpenRouter is off for chat")
    }
}
