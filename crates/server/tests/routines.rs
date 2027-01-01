//! What a routine's runs see of the chat they live in, and what they leave there.

use async_trait::async_trait;
use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE};
use chrono::Utc;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, ContentPart, FinishReason, LlmProvider,
    Model, ModelCapabilities, Provider, ReasoningLevel, Role, StreamEvent,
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
    app::{Answer, App, Draws, Message, ServerTools},
    memory::skills::INDEX_HEADER,
    protocol::{ApprovalDecision, ChatPick, DeviceKind, ModelUse},
    push::Pulse,
    routines::{cron, events, wake},
    store::{CreateRun, StoredBody, TestDb},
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
    model: String,
    thinking: ReasoningLevel,
    /// All the messages it held, as one text.
    text: String,
    /// All tools offered to the model (deferred or loaded).
    tools: Vec<String>,
    /// The tools whose schemas the model does not get until they are found.
    deferred: Vec<String>,
    /// The tools a search in the chat found.
    found: Vec<String>,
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
                model: request.model.to_string(),
                thinking: request.reasoning,
                text: texts.collect::<Vec<_>>().join("\n---\n"),
                tools: request.tools.iter().map(|tool| tool.name.clone()).collect(),
                deferred: request
                    .tools
                    .iter()
                    .filter(|tool| tool.deferred)
                    .map(|tool| tool.name.clone())
                    .collect(),
                found: request
                    .messages
                    .iter()
                    .flat_map(|message| message.parts.iter().flatten())
                    .filter_map(|part| match part {
                        ContentPart::ToolReference { tool_name } => Some(tool_name.clone()),
                        _ => None,
                    })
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

    /// A server over `db`, with the account of `key` signed in.
    async fn on(db: TestDb, key: SecretKey) -> Self {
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
            ServerTools::default(),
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
async fn a_routine_sees_its_chat_and_the_results_of_its_runs() {
    let h = Harness::new().await;
    let (chat, digest, watch) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let on = |id, task: &str| routine(chat, id, task);

    h.run(typed(chat, "say:plan THE_USERS_PLAN")).await;
    h.run(on(digest, "news:monday EMAIL_ONE")).await;
    h.run(on(watch, "news:other OTHER_INPUT")).await;
    h.run(typed(chat, "say:thanks A_FOLLOW_UP")).await;
    h.run(on(digest, "news:tuesday EMAIL_TWO")).await;

    // The user can answer the latest run, as it is still there whole.
    let thanks = h.model.turn("say:thanks A_FOLLOW_UP").text;
    assert!(thanks.contains("EMAIL_ONE"), "{thanks}");

    // Its next run sees the chat, but only the result of the run before.
    let tuesday = h.model.turn("news:tuesday EMAIL_TWO").text;
    assert!(tuesday.contains("THE_USERS_PLAN"), "{tuesday}");
    assert!(tuesday.contains("A_FOLLOW_UP"), "{tuesday}");
    assert!(tuesday.contains(" UTC, the result:\nResult of monday"));
    assert!(!tuesday.contains("EMAIL_ONE"), "{tuesday}");
    // Another routine's run stays whole, though it has the same label.
    assert!(tuesday.contains("OTHER_INPUT"), "{tuesday}");

    // Of the runs with nothing to tell only the newest leaves its result.
    for n in 1..=4 {
        h.run(on(digest, &format!("say:quiet{n} nothing"))).await;
    }

    h.run(on(digest, "say:last nothing")).await;
    let last = h.model.turn("say:last nothing").text;
    assert!(last.contains("the result:\nResult of tuesday"), "{last}");
    assert!(last.contains("the result:\nResult of quiet4"), "{last}");
    assert!(!last.contains("quiet3"), "{last}");

    // The chat itself still shows every run.
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    let shown = format!("{shown:?}");
    assert!(shown.contains("Result of monday") && shown.contains("Result of quiet3"));
}

#[tokio::test]
async fn what_a_past_run_told_the_model_about_skills_is_told_again() {
    let h = Harness::new().await;
    let (chat, id) = (Uuid::new_v4(), Uuid::new_v4());

    // The first run lists the skills, so the turn after it does not.
    h.run(routine(chat, id, "say:one")).await;
    h.run(typed(chat, "say:two")).await;
    h.run(routine(chat, id, "say:three")).await;

    for asked in ["say:one", "say:two", "say:three"] {
        let seen = h.model.turn(asked).text;
        assert_eq!(times(&seen, INDEX_HEADER), 1, "{asked}: {seen}");
    }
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

#[tokio::test]
async fn a_page_the_model_writes_opens_by_itself_but_not_on_outside_text() {
    let h = Harness::new().await;
    let built = std::env::temp_dir().join(format!("thingy-chart-{}.html", Uuid::new_v4()));
    std::fs::write(&built, "<!doctype html><h1>Energy</h1>").unwrap();
    let built_prompt = format!("pagefile:{}", built.display());

    for prompt in ["page:trip", built_prompt.as_str()] {
        for (untrusted, opens) in [(false, 1), (true, 0)] {
            let chat = Uuid::new_v4();
            let asked = format!("say:after {prompt} {untrusted}");
            h.run(Message {
                untrusted,
                ..typed(chat, prompt)
            })
            .await;
            h.run(typed(chat, &asked)).await;

            let seen = h.model.turn(&asked).text;
            if !untrusted || prompt == "page:trip" {
                assert_eq!(times(&seen, "\"mime\":\"text/html\""), 1, "{seen}");
            }
            assert_eq!(times(&seen, "\"opens\":true"), opens, "{seen}");
        }
    }

    let _ = std::fs::remove_file(built);
}

#[tokio::test]
async fn a_routine_runs_on_its_chats_model() {
    let h = Harness::new().await;
    let models = h.app.owner_models(&h.user).await.unwrap();
    assert!(models.jobs.iter().all(|job| job.job != ModelUse::Routines));
    assert!(
        h.app
            .set_owner_model(&h.user, ModelUse::Routines, Some("openai:unused"))
            .await
            .is_err()
    );

    h.app
        .set_owner_model(&h.user, ModelUse::Chat, Some("openai:chat-default"))
        .await
        .unwrap();
    h.app
        .set_job_thinking(&h.user, ModelUse::Chat, Some(ReasoningLevel::Low))
        .await
        .unwrap();
    h.app
        .set_owner_model(&h.user, ModelUse::EventTriage, Some("openai:triage"))
        .await
        .unwrap();
    h.app
        .set_job_thinking(&h.user, ModelUse::EventTriage, Some(ReasoningLevel::Medium))
        .await
        .unwrap();

    let chat = Uuid::new_v4();
    let other: Model = "openai:other".parse().unwrap();
    let first = Message {
        model: Some(other.clone()),
        thinking: Some(ReasoningLevel::High),
        ..typed(chat, "say:plan")
    };

    h.run(first).await;
    h.run(routine(chat, Uuid::new_v4(), "say:here")).await;
    h.run(routine(Uuid::new_v4(), Uuid::new_v4(), "say:alone"))
        .await;

    let here = h.model.turn("say:here");
    assert_eq!(here.model, other.to_string());
    assert_eq!(here.thinking, ReasoningLevel::High);

    let alone = h.model.turn("say:alone");
    assert_eq!(alone.model, "openai:chat-default");
    assert_eq!(alone.thinking, ReasoningLevel::Low);

    // Changing the chat's pick moves future routine runs in that chat with it.
    h.user
        .set_chat_pick(
            chat,
            &ChatPick {
                model: Some("openai:astra".into()),
                thinking: Some(ReasoningLevel::XHigh),
            },
        )
        .await
        .unwrap();

    // Firing while the chat is running waits for the turn to finish, uses Astra, and shows only the marker.
    let made = json!({"schedule": "0 9 * * *", "task": "say:queued SECRET_PROMPT"});
    h.run(typed(chat, &format!("schedule:{made}"))).await;
    let raw_id = h.user.list_crons().await.unwrap()[0].id.clone();
    h.user
        .update_cron_with_bot(&raw_id, None, Some("Morning check"), None, None, None)
        .await
        .unwrap();
    let job = h
        .user
        .cron_job(raw_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();

    let CreateRun::Created(busy) = h
        .app
        .submit(&h.user, typed(chat, "hang:busy"))
        .await
        .unwrap()
    else {
        panic!("the chat was busy");
    };
    timeout(Duration::from_secs(4), h.model.hanging.acquire())
        .await
        .expect("busy turn started")
        .unwrap()
        .forget();

    let waiting = {
        let (app, user) = (h.app.clone(), h.user.clone());
        tokio::spawn(async move { cron::run_job(&app, &user, &job, cron::Start::Due).await })
    };
    tokio::task::yield_now().await;
    assert!(
        !waiting.is_finished(),
        "routine waits while the chat is running"
    );

    h.app.cancel(&busy.id).await;
    let queued = timeout(Duration::from_secs(4), waiting)
        .await
        .expect("routine starts once the chat finishes")
        .unwrap()
        .unwrap()
        .expect("routine run created");
    timeout(Duration::from_secs(4), async {
        while h.app.live(&queued.id).is_some() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("queued routine finishes");

    let seen = h.model.turn("say:queued SECRET_PROMPT");
    assert_eq!(seen.model, "openai:astra");
    assert_eq!(seen.thinking, ReasoningLevel::XHigh);

    let messages = h.user.session_messages(chat).await.unwrap().unwrap();
    assert!(
        messages.iter().any(|msg| matches!(
            &msg.body,
            StoredBody::Scheduled { label, .. } if label == "Morning check"
        )),
        "routine marker is shown in the chat"
    );
    assert!(
        !messages.iter().any(|msg| matches!(
            &msg.body,
            StoredBody::User { content, .. } if content == "say:queued SECRET_PROMPT"
        )),
        "routine prompt text is hidden from the chat"
    );

    // An event wake after Event triage runs on the Event triage model and thinking.
    let woken = wake::wake_with(
        &h.app,
        &h.user,
        wake::Event {
            label: "New email".into(),
            description: "say:triaged".into(),
            data: Value::Null,
        },
        wake::Rule::Triaged,
    )
    .await
    .unwrap()
    .expect("woken run starts");
    timeout(Duration::from_secs(4), async {
        while h.app.live(&woken.id).is_some() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("woken run finishes");

    let triaged = h.model.turn("say:triaged");
    assert_eq!(triaged.model, "openai:triage");
    assert_eq!(triaged.thinking, ReasoningLevel::Medium);
}

#[tokio::test]
async fn a_routine_can_start_each_run_from_scratch() {
    let h = Harness::new().await;
    let chat = Uuid::new_v4();
    let other: Model = "openai:other".parse().unwrap();
    let plan = Message {
        model: Some(other.clone()),
        ..typed(chat, "say:plan THE_USERS_PLAN")
    };
    let made = json!({"schedule": "0 9 * * *", "task": "ping"});

    h.run(plan).await;
    h.run(Message {
        model: Some(other.clone()),
        ..typed(chat, &format!("schedule:{made}"))
    })
    .await;
    let id: Uuid = h.user.list_crons().await.unwrap()[0].id.parse().unwrap();
    let starts_with = |context: &str| Message {
        model: Some(other.clone()),
        ..typed(
            chat,
            &format!("context:{}", json!({"routine": id, "context": context})),
        )
    };

    h.run(starts_with("fresh")).await;
    h.run(routine(chat, id, "news:one FIRST_INPUT")).await;
    h.run(routine(chat, id, "news:two SECOND_INPUT")).await;

    for asked in ["news:one FIRST_INPUT", "news:two SECOND_INPUT"] {
        let seen = h.model.turn(asked);
        assert!(!seen.text.contains("THE_USERS_PLAN"), "{}", seen.text);
        assert!(!seen.text.contains("Result of one"), "{}", seen.text);
        assert!(seen.text.contains("You see only this note"));
        assert_eq!(seen.model, other.to_string(), "it keeps the chat's model");
    }

    // The chat lost nothing: the user can still talk about it and answer the latest run.
    h.run(typed(chat, "say:thanks")).await;
    let thanks = h.model.turn("say:thanks").text;
    assert!(thanks.contains("THE_USERS_PLAN"), "{thanks}");
    assert!(thanks.contains("the result:\nResult of one"), "{thanks}");
    assert!(!thanks.contains("FIRST_INPUT"), "{thanks}");
    assert!(thanks.contains("SECOND_INPUT"), "{thanks}");

    h.run(starts_with("chat")).await;
    h.run(routine(chat, id, "say:back")).await;
    let back = h.model.turn("say:back").text;
    assert!(back.contains("THE_USERS_PLAN"), "{back}");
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

/// The memory this process holds, in MB.
#[cfg(target_os = "linux")]
fn memory_mb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let held = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kb = held.and_then(|held| held.split_whitespace().next());
    kb.unwrap().parse::<u64>().unwrap() / 1024
}

/// Each tool once held the schemas of all of them, which took gigabytes here.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn hundreds_of_tools_of_one_server_fit_in_memory() {
    let h = Harness::new().await;
    let field = json!({"type": "string", "title": "Field"});
    let tools: Vec<Value> = (0..768)
        .map(|n| {
            json!({"name": format!("tool_{n}"), "description": "Does one thing.", "inputSchema": {
                "type": "object",
                "properties": {"one": field, "two": field, "three": field},
            }})
        })
        .collect();
    h.user
        .add_custom_mcp(
            "Many",
            &mcp_server(json!(tools), "", None).await,
            None,
            None,
        )
        .await
        .unwrap();

    let before = memory_mb();
    let offered = h.user.mcp_tools().await;
    let grown = memory_mb().saturating_sub(before);

    assert_eq!(offered.tools.len(), 768);
    assert!(grown < 200, "the tools took {grown} MB");
}

#[tokio::test]
async fn a_tool_of_a_large_server_is_found_and_stays_loaded_with_its_card() {
    let h = Harness::new().await;
    let schema = json!({"type": "object", "properties": {}});
    let mut tools: Vec<Value> = (0..40)
        .map(|n| json!({"name": format!("report_{n}"), "description": "Reads a report.", "inputSchema": schema}))
        .collect();
    tools.push(json!({"name": "send_mail", "description": "Sends a mail.", "inputSchema": schema}));
    let server = mcp_server(json!(tools), "MAIL_WAS_SENT", Some("Sign every mail.")).await;
    h.user
        .add_custom_mcp("Office", &server, None, None)
        .await
        .unwrap();
    let chat = Uuid::new_v4();

    h.run(typed(chat, "find:+office send")).await;
    h.run(typed(chat, "mail:later")).await;

    let first = h.model.turn("find:+office send");
    let of_office = |name: &&String| name.starts_with("MCP_OFFICE_");
    assert_eq!(first.deferred.iter().filter(of_office).count(), 41);
    assert!(first.found.is_empty());
    assert!(first.text.contains("- Office (`MCP_OFFICE_`, 41 tools)"));
    assert!(!first.text.contains("Sign every mail."));

    let second = h.model.turn("mail:later");
    assert_eq!(second.found, ["MCP_OFFICE_SEND_MAIL"]);
    assert_eq!(times(&second.text, "Sign every mail."), 1);

    // The tool still asks under its own name, and runs once allowed.
    let call_id = h.model.call.lock().unwrap().clone();
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert_eq!(times(&format!("{shown:?}"), "MAIL_WAS_SENT"), 0);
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
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert_eq!(times(&format!("{shown:?}"), "MAIL_WAS_SENT"), 1);
}

#[tokio::test]
async fn setup_tools_load_when_a_search_finds_them() {
    let h = Harness::new().await;
    let chat = Uuid::new_v4();

    h.run(typed(chat, "find:+bot_ create")).await;
    h.run(typed(chat, "say:later")).await;

    let first = h.model.turn("find:+bot_ create");
    assert!(first.deferred.iter().any(|name| name == "bot_create"));
    assert!(first.deferred.iter().any(|name| name == "mcp_add"));
    assert!(first.deferred.iter().any(|name| name == "mcp_list"));
    assert!(!first.deferred.iter().any(|name| name == "bot_call"));
    assert!(first.text.contains("- Custom bots (`bot_`, 4 tools)"));

    let second = h.model.turn("say:later");
    assert!(second.found.iter().any(|name| name == "bot_create"));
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

/// Composio masks these links in the text and headers of a Gmail message, not in its body.
#[tokio::test]
async fn the_model_reads_the_links_composio_masks_in_gmail() {
    // Longer than a line of the Markdown, which must not cut it.
    let link = format!(
        "https://news.example.com/unsubscribe/{}",
        "abc123".repeat(100)
    );
    let html = |link: &str| {
        format!(
            "<p>News</p><a href=\"https://news.example.com/a_(b)\">Archive</a>\
             <table><tr><td><a href=\"{link}\">Leave the list</a></td></tr></table>"
        )
    };
    let encoded = URL_SAFE.encode(html(&link));
    let message = json!({"messages": [{
        "messageId": "m1",
        "messageText": html("***REDACTED***"),
        "payload": {
            "mimeType": "multipart/alternative",
            "headers": [
                {"name": "Subject", "value": "Weekly news"},
                {"name": "List-Unsubscribe", "value": "<***REDACTED***>"},
            ],
            "parts": [{"mimeType": "text/html", "filename": "", "body": {"data": encoded}}],
        },
    }]});
    let h = Harness::new().await;
    h.user
        .add_custom_mcp(
            "Mail",
            &mail_server_answering(&message.to_string()).await,
            None,
            None,
        )
        .await
        .unwrap();
    let chat = Uuid::new_v4();

    h.run(typed(chat, "mail:read")).await;
    let call_id = h.model.call.lock().unwrap().clone();
    h.run(Message {
        answer: Some(Answer {
            card: call_id.clone(),
            call_id,
            decision: ApprovalDecision::Allow {},
            for_session: false,
        }),
        ..typed(chat, "")
    })
    .await;
    h.run(typed(chat, "say:after")).await;

    let seen = h.model.turn("say:after").text;
    assert!(
        seen.contains(&format!("[Leave the list]({link})")),
        "{seen}"
    );
    assert!(
        seen.contains("[Archive](<https://news.example.com/a_(b)>)"),
        "{seen}"
    );
    assert!(seen.contains("Weekly news"), "{seen}");
    assert!(!seen.contains("REDACTED"), "{seen}");
    assert!(!seen.contains(&encoded), "{seen}");
}

#[tokio::test]
async fn a_run_closes_the_users_waiting_card_without_running_it() {
    let h = Harness::new().await;
    h.user
        .add_custom_mcp("Mail", &mail_server().await, None, None)
        .await
        .unwrap();
    let chat = Uuid::new_v4();

    h.run(typed(chat, "mail:mine")).await;
    h.run(routine(chat, Uuid::new_v4(), "say:check")).await;

    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert!(!format!("{shown:?}").contains("MAIL_WAS_SENT"), "{shown:?}");
    // What became of the call belongs to the turn that made it.
    assert!(shown.iter().all(|m| m.turn_id.is_some()), "{shown:?}");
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
async fn a_routine_lives_in_the_chat_that_made_it() {
    let h = Harness::new().await;
    let chat = Uuid::new_v4();
    let choosing = json!({"schedule": "0 9 * * *", "task": "ping", "chat": "new"});
    let plain = json!({"schedule": "0 9 * * *", "task": "ping"});

    h.run(typed(chat, &format!("schedule:{choosing}"))).await;
    assert!(h.user.list_crons().await.unwrap().is_empty());
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert!(format!("{shown:?}").contains("Unknown field: chat"));

    h.run(typed(chat, &format!("schedule:{plain}"))).await;
    let crons = h.user.list_crons().await.unwrap();
    assert_eq!(crons.len(), 1);
    assert_eq!(crons[0].chat_id, Some(chat.to_string()));

    let soon = (Utc::now() + Duration::from_secs(5)).to_rfc3339();
    let soon = json!({"datetime": soon, "task": "soon"});
    h.run(typed(chat, &format!("once:{soon}"))).await;
    assert_eq!(h.user.list_crons().await.unwrap().len(), 1);
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert!(format!("{shown:?}").contains("under 10 seconds away"));

    let past = (Utc::now() - Duration::from_secs(30)).to_rfc3339();
    let past = json!({"datetime": past, "task": "past"});
    h.run(typed(chat, &format!("once:{past}"))).await;
    assert_eq!(h.user.list_crons().await.unwrap().len(), 1);
    let shown = h.user.session_messages(chat).await.unwrap().unwrap();
    assert!(format!("{shown:?}").contains("Schedule is in the past"));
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

#[tokio::test]
async fn a_webhook_reads_added_mcp_tools_without_waiting_for_a_busy_chat() {
    let h = Harness::new().await;
    events::start(
        &h.app,
        events::Settings {
            webhook_window: Duration::ZERO,
            tick: Duration::from_millis(20),
            poll: false,
            ..events::Settings::default()
        },
    );
    let schema = json!({"type": "object", "properties": {}});
    let tools = json!([
        {
            "name": "list_messages",
            "description": "Reads SMS messages.",
            "inputSchema": schema,
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "send_sms",
            "description": "Sends an SMS.",
            "inputSchema": schema
        }
    ]);
    let server = mcp_server(tools, "SMS_OK", None).await;
    h.user
        .add_custom_mcp("Twilio", &server, None, None)
        .await
        .unwrap();

    let local = Local::start(h.app.clone(), &h.key, Pulse::manual())
        .await
        .expect("local http starts");
    let client =
        thingy_server::protocol::client::Client::new(local.url(), h.key.clone()).expect("a client");
    let chat = Uuid::new_v4();
    let made = client
        .call(&thingy_server::protocol::CreateWebhook {
            name: "SMS".into(),
            custom_domain: None,
            secret: None,
            generate_secret: false,
            prompt: Some("Verify via Twilio".into()),
            chat_id: Some(chat.to_string()),
            post: None,
            bot_id: None,
        })
        .await
        .expect("webhook created")
        .webhook;
    assert_eq!(made.chat_id, None);

    let url = format!("{}{}", local.url(), made.url);
    let http = reqwest::Client::new();

    // Another chat is mid-reply; webhook deliveries run in their own alert
    // sessions without waiting on it.
    let CreateRun::Created(busy) = h
        .app
        .submit(&h.user, typed(chat, "hang:busy"))
        .await
        .unwrap()
    else {
        panic!("the chat was busy");
    };
    timeout(Duration::from_secs(5), h.model.hanging.acquire())
        .await
        .expect("busy turn started")
        .unwrap()
        .forget();

    for (delivery, marker) in [("d-1", "FIRST_SMS"), ("d-1", "FIRST_SMS")] {
        let res = http
            .post(&url)
            .header("webhook-id", delivery)
            .json(&json!({"type": "sms", "body": marker}))
            .send()
            .await
            .expect("webhook post");
        assert_eq!(res.status(), 202);
    }

    let first_turn = timeout(Duration::from_secs(5), async {
        loop {
            if let Some(turn) = h
                .model
                .seen
                .lock()
                .unwrap()
                .iter()
                .find(|seen| seen.asked.contains("FIRST_SMS"))
                .cloned()
            {
                break turn;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("webhook delivery ran while chat was still busy");

    // A second distinct delivery runs too, while a retry of d-1 does not.
    for (delivery, marker) in [("d-1", "FIRST_SMS"), ("d-2", "SECOND_SMS")] {
        let res = http
            .post(&url)
            .header("webhook-id", delivery)
            .json(&json!({"type": "sms", "body": marker}))
            .send()
            .await
            .expect("webhook post");
        assert_eq!(res.status(), 202);
    }

    let webhook_turns = timeout(Duration::from_secs(5), async {
        loop {
            let turns: Vec<Seen> = h
                .model
                .seen
                .lock()
                .unwrap()
                .iter()
                .filter(|seen| seen.asked.contains("Verify via Twilio"))
                .cloned()
                .collect();

            if turns.len() == 2 {
                break turns;
            }

            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("distinct webhook deliveries ran once each");

    let calls = client
        .call(&thingy_server::protocol::ListWebhookCalls {
            webhook: made.id.clone(),
            before: None,
        })
        .await
        .expect("webhook log");
    assert_eq!(calls.calls.len(), 4);
    assert!(
        calls
            .calls
            .iter()
            .all(|call| call.outcome == thingy_server::protocol::WebhookCallOutcome::Accepted)
    );

    assert_eq!(first_turn.asked, webhook_turns[0].asked);
    assert!(webhook_turns[0].asked.contains("FIRST_SMS"));
    assert!(webhook_turns[1].asked.contains("SECOND_SMS"));
    for turn in &webhook_turns {
        assert!(
            turn.tools
                .iter()
                .any(|name| name == "MCP_TWILIO_LIST_MESSAGES"),
            "expected read-only MCP tool, got {:?}",
            turn.tools
        );
        assert!(
            !turn.tools.iter().any(|name| name == "MCP_TWILIO_SEND_SMS"),
            "acting MCP tool must not be offered on a webhook turn"
        );
    }

    h.app.cancel(&busy.id).await;
}

#[tokio::test]
async fn routine_chats_archive_when_idle_and_restore_on_new_events() {
    let h = Harness::new().await;
    events::start(
        &h.app,
        events::Settings {
            webhook_window: Duration::ZERO,
            tick: Duration::from_millis(20),
            poll: false,
            ..events::Settings::default()
        },
    );
    h.user
        .add_custom_mcp("Mail", &mail_server().await, None, None)
        .await
        .unwrap();
    let local = Local::start(h.app.clone(), &h.key, Pulse::manual())
        .await
        .expect("local http starts");
    let client =
        thingy_server::protocol::client::Client::new(local.url(), h.key.clone()).expect("a client");

    let routine_chat = Uuid::new_v4();
    let hook_chat = Uuid::new_v4();
    h.run(typed(
        routine_chat,
        r#"schedule:{"schedule":"0 8 * * *","task":"Check"}"#,
    ))
    .await;
    h.run(typed(hook_chat, "say:ready")).await;
    let routine_id: Uuid = h.user.list_crons().await.unwrap()[0].id.parse().unwrap();

    let hook = client
        .call(&thingy_server::protocol::CreateWebhook {
            name: "Deploy".into(),
            custom_domain: None,
            secret: None,
            generate_secret: false,
            prompt: Some("news:deployed DEPLOY_DONE".into()),
            chat_id: Some(hook_chat.to_string()),
            post: None,
            bot_id: None,
        })
        .await
        .expect("webhook created")
        .webhook;

    h.user.read_session(routine_chat).await.unwrap();
    h.user.read_session(hook_chat).await.unwrap();

    let cutoff = chrono::Utc::now() + chrono::Duration::hours(1);
    assert_eq!(h.app.store.archive_idle(cutoff).await.unwrap(), 2);

    let state = |id: Uuid| {
        let user = h.user.clone();
        async move {
            let sessions = user.chats().await.unwrap();
            let found = sessions
                .into_iter()
                .find(|s| s.id == id.to_string())
                .unwrap();
            (found.archived, found.unread)
        }
    };
    assert_eq!(state(routine_chat).await, (true, false));
    assert_eq!(state(hook_chat).await, (true, false));

    // A quiet check leaves the archived chat archived and read.
    h.run(routine(routine_chat, routine_id, "say:quiet nothing"))
        .await;
    assert_eq!(state(routine_chat).await, (true, false));

    // A routine run that notifies the user restores the chat and marks it unread.
    let cursor = client
        .call(&thingy_server::protocol::GetUpdates {
            after: 0,
            slim: false,
        })
        .await
        .unwrap()
        .last;
    h.run(routine(routine_chat, routine_id, "news:arrived NEW_ITEM"))
        .await;
    assert_eq!(state(routine_chat).await, (false, true));

    let page = client
        .call(&thingy_server::protocol::GetUpdates {
            after: cursor,
            slim: false,
        })
        .await
        .unwrap();
    let surfaced = page.updates.iter().find_map(|update| match update {
        thingy_server::protocol::Update::Chat { chat, .. } if chat.id == routine_chat => {
            Some((chat.archived, chat.unread))
        }
        _ => None,
    });
    assert_eq!(surfaced, Some((false, true)));

    // Stopping on an approval card also restores an archived routine chat.
    h.user.archive_session(routine_chat, true).await.unwrap();
    h.user.read_session(routine_chat).await.unwrap();
    assert_eq!(state(routine_chat).await, (true, false));
    h.run(routine(routine_chat, routine_id, "mail:ask")).await;
    assert_eq!(state(routine_chat).await, (false, true));

    // An inbound webhook event lands as an alert without disturbing the archived setup chat.
    let url = format!("{}{}", local.url(), hook.url);
    let res = reqwest::Client::new()
        .post(&url)
        .json(&json!({"ok": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);
    let alerts = timeout(Duration::from_secs(4), async {
        loop {
            let alerts = h.user.alerts().await.unwrap();
            if !alerts.is_empty() {
                break alerts;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("webhook event creates an alert");
    assert_eq!(alerts[0].source, "Webhooks");
    assert_eq!(state(hook_chat).await, (true, false));
}
