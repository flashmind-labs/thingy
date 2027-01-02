//! What a routine's runs see of the chat they live in, and what they leave there.

use async_trait::async_trait;
use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Model,
    ModelCapabilities, Provider, Role, StreamEvent,
};
use iroh::SecretKey;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use thingy_server::{
    account::user::User,
    agent::models::ModelChoices,
    api::http::Local,
    app::{Answer, App, ConfigServiceKeys, Draws, Message, ServerKeysRuntime, ServerTools},
    protocol::{ApprovalDecision, DeviceKind, RunEvent},
    push::Pulse,
    routines::cron,
    store::{CreateRun, TestDb},
};
use tokio::{
    net::TcpListener,
    process::Command,
    sync::Semaphore,
    time::{sleep, timeout},
};
use uuid::Uuid;

/// The first request of a turn.
#[derive(Debug, Clone)]
struct Seen {
    asked: String,
    /// All the messages it held, as one text.
    text: String,
    /// The tools whose schemas the model does not get until they are found.
    deferred: Vec<String>,
}

/// Does what the message says, `<action>:<name> <the rest>`, and ends on `Result of <name>`.
struct Scripted {
    seen: Mutex<Vec<Seen>>,
    /// What its last call returned.
    result: Mutex<String>,
    /// The id of the last call it made.
    call: Mutex<String>,
    hanging: Semaphore,
}

impl Scripted {
    /// What the turn that started on `asked` saw.
    fn turn(&self, asked: &str) -> Seen {
        let seen = self.seen.lock().unwrap();
        let turn = seen.iter().find(|seen| seen.asked == asked).cloned();
        turn.unwrap_or_else(|| panic!("no turn started on {asked:?}"))
    }
}

#[async_trait]
impl LlmProvider for Scripted {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    async fn capabilities(&self, _model: &Model) -> ModelCapabilities {
        ModelCapabilities {
            reasoning: true,
            ..ModelCapabilities::default()
        }
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let main = request.tools.iter().any(|tool| tool.name == "notify_user")
            || request.tools.iter().any(|tool| tool.name == "cron_create")
            // A typed turn on outside text has neither.
            || request.tools.iter().any(|tool| tool.name == "send_file");
        let last = request.messages.last().map(|message| message.role);
        let asked = request
            .messages
            .iter()
            .rfind(|message| message.role == Role::User)
            .map(|message| message.content.to_string())
            .unwrap_or_default();
        if let Some(result) = request.messages.last().filter(|m| m.role == Role::Tool) {
            *self.result.lock().unwrap() = result.content.to_string();
        }

        let command = asked
            .strip_prefix("Webhook instructions:\n")
            .and_then(|rest| rest.lines().next())
            .unwrap_or(asked.as_str());
        let (action, rest) = command.split_once(':').unwrap_or(("say", command));
        let word = rest.split_whitespace().next().unwrap_or_default();
        let reply = format!("Result of {word}");
        let hangs = main && action == "hang" && last == Some(Role::Tool);
        let mail = request
            .tools
            .iter()
            .find(|tool| tool.name.to_uppercase().contains("SEND_MAIL"))
            .map(|tool| tool.name.clone());
        let call = match (main && last != Some(Role::Tool), action) {
            (true, "film") => Some((
                "video_gen".to_owned(),
                json!({"prompt": "A duel", "first_frame": {"attached": 1}}),
            )),
            (true, "draw") => Some((
                "image_gen".to_owned(),
                json!({"prompt": "A duel", "images": [{"attached": 1}]}),
            )),
            (true, "news") => Some(("notify_user".to_owned(), json!({}))),
            (true, "mail") => Some((mail.expect("the mail tool is offered"), json!({}))),
            (true, "find") => Some(("tool_search".to_owned(), json!({"query": rest}))),
            (true, "page") => Some((
                "send_file".to_owned(),
                json!({"source": {"text": "<!doctype html><h1>Trip</h1>"}, "name": "Trip plan.html"}),
            )),
            (true, "pagefile") => Some((
                "send_file".to_owned(),
                json!({"source": {"path": rest.trim()}}),
            )),
            (true, "hang") => Some((
                "memory".to_owned(),
                json!({"action": "store", "content": "x"}),
            )),
            (true, "schedule") => Some((
                "cron_create".to_owned(),
                serde_json::from_str(rest).expect("arguments"),
            )),
            (true, "remind") => Some((
                "schedule_once".to_owned(),
                json!({"datetime": "2999-01-01T09:00:00Z", "task": rest}),
            )),
            (true, "once") => Some((
                "schedule_once".to_owned(),
                serde_json::from_str(rest).expect("arguments"),
            )),
            (true, "wake") => Some((
                "wake_me".to_owned(),
                serde_json::from_str(rest).expect("arguments"),
            )),
            (true, "context") => Some((
                "routine_context".to_owned(),
                serde_json::from_str(rest).expect("arguments"),
            )),
            _ => None,
        };
        let id = Uuid::new_v4().to_string();

        if main && last != Some(Role::Tool) {
            let texts = request.messages.iter().map(|m| m.content.as_str());
            self.seen.lock().unwrap().push(Seen {
                text: texts.collect::<Vec<_>>().join("\n---\n"),
                deferred: request
                    .tools
                    .iter()
                    .filter(|tool| tool.deferred)
                    .map(|tool| tool.name.clone())
                    .collect(),
                asked: asked.clone(),
            });
        }

        if call.is_some() {
            *self.call.lock().unwrap() = id.clone();
        }

        if hangs {
            self.hanging.add_permits(1);
            return Box::pin(futures::stream::pending());
        }

        Box::pin(async_stream::stream! {
            if let Some((name, args)) = call {
                yield Ok(StreamEvent::ToolCallStart { index: 0, id, name });
                yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: args.to_string() });
                yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
            } else {
                yield Ok(StreamEvent::ContentDelta(if main { reply } else { "{}".into() }));
                yield Ok(StreamEvent::Finished(FinishReason::Stop));
            }
        })
    }
}

struct Harness {
    db: TestDb,
    app: Arc<App>,
    user: Arc<User>,
    key: SecretKey,
    model: Arc<Scripted>,
}

impl Harness {
    async fn new() -> Self {
        let _ = thingy_proto::https::crypto_provider().install_default();
        Self::on(TestDb::new().await.unwrap(), SecretKey::generate()).await
    }

    /// A server with a Google AI key, so it can make media.
    async fn with_media() -> Self {
        let _ = thingy_proto::https::crypto_provider().install_default();
        let keys = ConfigServiceKeys {
            google: Some("google-key".to_owned().into()),
            ..ConfigServiceKeys::default()
        };
        let tools = ServerTools {
            server_keys: Some(Arc::new(ServerKeysRuntime::from_config(&keys))),
            ..ServerTools::default()
        };
        Self::with_tools(TestDb::new().await.unwrap(), SecretKey::generate(), tools).await
    }

    /// A server over `db`, with the account of `key` signed in.
    async fn on(db: TestDb, key: SecretKey) -> Self {
        Self::with_tools(db, key, ServerTools::default()).await
    }

    async fn with_tools(db: TestDb, key: SecretKey, tools: ServerTools) -> Self {
        let model = Arc::new(Scripted {
            seen: Mutex::default(),
            result: Mutex::default(),
            call: Mutex::default(),
            hanging: Semaphore::new(0),
        });
        let app = App::new(
            db.store().await.unwrap(),
            model.clone(),
            AgentLlmConfig::new("openai:test".parse().unwrap()),
            tools,
            ModelChoices::only("openai:test".parse().unwrap()),
        );
        let user = app.sign_in(&key.public()).await.unwrap().unwrap().user;
        Self {
            db,
            app,
            user,
            key,
            model,
        }
    }

    async fn run(&self, message: Message) {
        let CreateRun::Created(run) = self.app.submit(&self.user, message).await.unwrap() else {
            panic!("the run was not created");
        };

        timeout(Duration::from_secs(20), async {
            while self.app.live(&run.id).is_some() {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the run finishes");
    }

    /// Runs the routines that are due, until the test ends.
    fn schedule(&self, logs: &Path) {
        let runner = cron::start(self.app.clone(), logs);
        tokio::spawn(async move { runner.start().await });
    }

    /// Makes the one-time reminder `task` due now.
    async fn due(&self, task: &str) {
        let crons = self.user.list_crons().await.unwrap();
        let reminder = crons.iter().find(|cron| cron.prompt == task).unwrap();
        let past = Some("2020-01-01T09:00:00+00:00");
        let user = &self.user;
        let changed = user.update_cron_with_bot(&reminder.id, None, None, past, None, None);
        assert!(changed.await.unwrap());
    }

    /// Waits until the routines saved are the ones that do `tasks`.
    async fn saved(&self, tasks: &[&str]) {
        timeout(Duration::from_secs(4), async {
            loop {
                let crons = self.user.list_crons().await.unwrap();
                let mut saved: Vec<_> = crons.iter().map(|cron| cron.prompt.as_str()).collect();
                saved.sort_unstable();

                if saved == tasks {
                    break;
                }

                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the routines saved are not {tasks:?}"));
    }
}

fn typed(chat: Uuid, text: &str) -> Message {
    Message {
        mentions: Vec::new(),
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: text.into(),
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
        origin: DeviceKind::Phone {},
        platform: None,
        draws: Draws::default(),
        handed: None,
        sight: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
    }
}

/// A run of `routine`; every routine here has the same label.
fn routine(chat: Uuid, routine: Uuid, task: &str) -> Message {
    Message {
        cron_id: Some(routine.to_string()),
        scheduled: Some("Check".into()),
        ..typed(chat, task)
    }
}

/// How many times `part` is in `text`.
fn times(text: &str, part: &str) -> usize {
    text.matches(part).count()
}

#[tokio::test]
async fn a_run_on_outside_text_sees_only_its_note() {
    let h = Harness::new().await;
    let chat = Uuid::new_v4();

    h.run(typed(chat, "say:plan THE_USERS_PLAN")).await;
    let outside = Message {
        untrusted: true,
        ..routine(chat, Uuid::new_v4(), "news:mail from a stranger")
    };
    h.run(outside).await;

    let seen = h.model.turn("news:mail from a stranger").text;
    assert!(!seen.contains("THE_USERS_PLAN"), "{seen}");
    assert!(seen.contains("You see only this note"), "{seen}");
}

/// The call names no model, so its details say which one the server chose. It fails on the
/// missing picture before it reaches the service.
#[tokio::test]
async fn a_media_call_says_which_model_and_provider_it_used() {
    let h = Harness::with_media().await;

    for (asked, model) in [
        ("film:duel", "google:gemini-omni-1.2-flash"),
        ("draw:duel", "google:gemini-nano-banana-3"),
    ] {
        let chat = Uuid::new_v4();
        let named = |arguments: &str| {
            let arguments: Value = serde_json::from_str(arguments).unwrap();
            assert_eq!(arguments["model"], model);
            assert_eq!(arguments["provider"], "Google AI");
        };

        let created = h.app.submit(&h.user, typed(chat, asked)).await.unwrap();
        let CreateRun::Created(run) = created else {
            panic!("the run was not created");
        };
        // The run's task has not been polled yet, so it is still live.
        let mut events = h.app.live(&run.id).unwrap().subscribe(0).live;
        let live = timeout(Duration::from_secs(4), async {
            loop {
                let event = events.recv().await.unwrap().event;
                if let RunEvent::ToolArguments { arguments, .. } = event {
                    break arguments;
                }
            }
        })
        .await
        .expect("the call starts");
        named(&live);

        timeout(Duration::from_secs(4), async {
            while h.app.live(&run.id).is_some() {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the run finishes");
        let saved = h.user.tool_arguments(chat).await.unwrap().unwrap();
        named(&saved[0].arguments);
    }
}

/// An MCP server with one tool, which acts, so a run asks before it.
async fn mail_server() -> String {
    mail_server_answering("MAIL_WAS_SENT").await
}

/// The mail server, whose tool answers with `reply`.
async fn mail_server_answering(reply: &str) -> String {
    let tools = json!([{
        "name": "send_mail",
        "description": "Sends a mail.",
        "inputSchema": {"type": "object", "properties": {}},
    }]);
    mcp_server(tools, reply, None).await
}

/// An MCP server that offers `tools`, each of which answers with `reply`, and may say how to use it.
async fn mcp_server(tools: Value, reply: &str, instructions: Option<&'static str>) -> String {
    let reply = reply.to_owned();
    let answer = async move |Json(body): Json<Value>| -> Response {
        let Some(id) = body.get("id").cloned() else {
            return StatusCode::ACCEPTED.into_response();
        };
        let result = match body["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": body["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "mail", "version": "1"},
                "instructions": instructions,
            }),
            Some("tools/list") => json!({"tools": tools}),
            Some("tools/call") => json!({"content": [{"type": "text", "text": reply}]}),
            _ => json!({}),
        };
        Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
    };

    let app = Router::new().route(
        "/mcp",
        post(answer).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    );
    let listener = TcpListener::bind(("127.0.0.3", 0)).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn a_run_that_asks_is_unfinished_until_it_is_answered() {
    let h = Harness::new().await;
    h.user
        .add_custom_mcp("Mail", &mail_server().await, None, None)
        .await
        .unwrap();
    let (chat, id) = (Uuid::new_v4(), Uuid::new_v4());

    // Nobody answers the first card, so the next run closes it without running its call.
    h.run(routine(chat, id, "mail:ignored")).await;
    h.run(routine(chat, id, "mail:answered")).await;

    // Even a server's only tool loads on demand.
    let first = h.model.turn("mail:ignored");
    assert!(
        first
            .deferred
            .iter()
            .any(|name| name == "MCP_MAIL_SEND_MAIL")
    );

    let second = h.model.turn("mail:answered").text;
    assert!(second.contains(" UTC did not finish."), "{second}");

    // The app's answer does not say which routine it is for.
    let call_id = h.model.call.lock().unwrap().clone();
    let allow = Message {
        answer: Some(Answer {
            card: call_id.clone(),
            call_id,
            decision: ApprovalDecision::Allow {},
            for_session: false,
        }),
        ..typed(chat, "")
    };
    h.run(allow).await;
    h.run(routine(chat, id, "say:after")).await;

    let after = h.model.turn("say:after").text;
    assert!(after.contains("the result:\nResult of answered"), "{after}");

    // Only the allowed call ran.
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert_eq!(times(&format!("{shown:?}"), "MAIL_WAS_SENT"), 1);
}

#[tokio::test]
async fn a_run_the_server_died_in_leaves_nothing_in_the_context() {
    let h = Harness::new().await;
    let chat = Uuid::new_v4();
    let created = h
        .app
        .submit(&h.user, routine(chat, Uuid::new_v4(), "hang:big BIG_EMAIL"))
        .await
        .unwrap();
    assert!(matches!(created, CreateRun::Created(_)));
    let hangs = timeout(Duration::from_secs(20), h.model.hanging.acquire()).await;
    hangs.expect("its tool ran").unwrap().forget();

    // Nothing the old server does reaches the database again, as when the process died.
    std::mem::forget(h.app);
    let after = Harness::on(h.db, h.key).await;
    after.app.recover().await.unwrap();
    after.run(typed(chat, "say:hello")).await;

    let seen = after.model.turn("say:hello").text;
    assert!(!seen.contains("BIG_EMAIL"), "{seen}");
}

#[tokio::test]
async fn a_reminder_due_while_the_server_stops_runs_after_the_restart() {
    let h = Harness::new().await;
    let logs = tempfile::tempdir().unwrap();
    let (chat, other) = (Uuid::new_v4(), Uuid::new_v4());
    h.run(typed(chat, "remind:say:early")).await;
    h.run(typed(other, "remind:say:late")).await;
    h.saved(&["say:early", "say:late"]).await;
    h.schedule(logs.path());

    // One comes up while its chat is busy, and still waits for it when the server stops.
    let CreateRun::Created(busy) = h.app.submit(&h.user, typed(chat, "hang:on")).await.unwrap()
    else {
        panic!("the chat was busy");
    };
    let hangs = timeout(Duration::from_secs(4), h.model.hanging.acquire()).await;
    hangs.expect("its tool ran").unwrap().forget();
    h.due("say:early").await;
    h.saved(&["say:late"]).await;

    // The other comes up while the server stops.
    h.app.drain(Duration::ZERO).await;
    h.due("say:late").await;
    h.app.cancel(&busy.id).await;
    h.saved(&["say:early", "say:late"]).await;

    let after = Harness::on(h.db, h.key).await;
    after.schedule(logs.path());
    after.saved(&[]).await;
    let ran = |task: &str| {
        let seen = after.model.seen.lock().unwrap();
        seen.iter().filter(|seen| seen.asked == task).count()
    };
    timeout(Duration::from_secs(4), async {
        while ran("say:early") == 0 || ran("say:late") == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("both run");
    assert_eq!((ran("say:early"), ran("say:late")), (1, 1));
}

#[tokio::test]
async fn work_left_running_wakes_its_chat_once_when_it_ends() {
    let h = Harness::new().await;
    let server = Local::start(h.app.clone(), &h.key, Pulse::manual())
        .await
        .unwrap();
    let url = Some(server.url().to_owned());
    h.app.set_public_url(url, h.user.id()).await.unwrap();
    let chat = Uuid::new_v4();
    let args = json!({"note": "SOURCE_SYNC, then offer the build", "check_after_minutes": 60});

    h.run(typed(chat, &format!("wake:{args}"))).await;
    let told = h.model.result.lock().unwrap().clone();
    let scripts: Vec<&str> = told
        .split("```sh\n")
        .skip(1)
        .filter_map(|block| block.split("```").next())
        .collect();
    let [new_work, _] = scripts[..] else {
        panic!("two scripts in {told}");
    };

    // The work ends while the chat is busy with another turn.
    let CreateRun::Created(busy) = h.app.submit(&h.user, typed(chat, "hang:on")).await.unwrap()
    else {
        panic!("the chat was busy");
    };
    let hangs = timeout(Duration::from_secs(20), h.model.hanging.acquire()).await;
    hangs.expect("its tool ran").unwrap().forget();

    // In the foreground, so the call has been answered once it returns.
    let script = new_work
        .replace(
            "YOUR COMMANDS",
            "echo 41% done; echo 'NO SPACE LEFT' >&2; exit 3",
        )
        .replace(" > /dev/null 2>&1 &", "");
    let ran = Command::new("sh").arg("-c").arg(script).output().await;
    let ran = ran.unwrap();
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(h.user.list_crons().await.unwrap().len(), 1, "the backup");

    h.app.cancel(&busy.id).await;
    let woken = timeout(Duration::from_secs(20), async {
        loop {
            let seen = h.model.seen.lock().unwrap().last().cloned();

            if let Some(seen) = seen.filter(|seen| seen.asked.contains("has ended")) {
                break seen;
            }

            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the chat is woken");
    assert!(woken.asked.contains("SOURCE_SYNC"), "{}", woken.asked);
    assert!(woken.asked.contains("Exit code: 3"), "{}", woken.asked);
    assert!(woken.asked.contains("NO SPACE LEFT"), "{}", woken.asked);

    // The backup is gone and the address is used up.
    timeout(Duration::from_secs(20), async {
        while !h.user.list_crons().await.unwrap().is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the backup goes");
    let address = new_work.split('"').find(|part| part.contains("/wake-"));
    let again = Command::new("curl")
        .args(["-s", "-o", "/dev/null", "-w", "%{http_code}", "-X", "POST"])
        .arg(address.unwrap().split('?').next().unwrap())
        .output()
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&again.stdout), "404");
}
