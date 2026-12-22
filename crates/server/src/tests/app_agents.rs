use super::*;
use crate::{
    agent::models::ModelChoices,
    app::ServerTools,
    protocol::{DeviceQuery, agent_of_step},
    store::TestDb,
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Model,
    Provider, ReasoningLevel, Role, StreamEvent, ToolCall, ToolRegistry,
};
use iroh::SecretKey;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::{sync::Barrier, time::timeout};

const WAIT: Duration = Duration::from_secs(20);

/// A model that does what its task names: `send` sends an email, `meet` and `hang` call those
/// tools; once a tool answered, it replies with the answer.
struct Fake;

#[async_trait]
impl LlmProvider for Fake {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let answered = request
            .messages
            .iter()
            .rfind(|message| message.role == Role::Tool)
            .map(|message| message.content.clone());
        let task = request
            .messages
            .iter()
            .find(|message| message.role == Role::User)
            .map(|message| message.content.clone())
            .unwrap_or_default();

        if let Some(answer) = answered {
            return reply(format!("result: {answer}"));
        }

        if task.ends_with("send") {
            call(
                "GMAIL_SEND_EMAIL",
                json!({"recipient_email": "a@example.com", "subject": "Hi", "body": "Hello"}),
            )
        } else if task.ends_with("meet") {
            call("meet", json!({}))
        } else if task.ends_with("hang") {
            call("hang", json!({}))
        } else {
            reply("nothing to do".to_owned())
        }
    }
}

fn call(name: &str, arguments: Value) -> CompletionStream {
    let name = name.to_owned();
    Box::pin(async_stream::stream! {
        yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name });
        yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: arguments.to_string() });
        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
    })
}

fn reply(text: String) -> CompletionStream {
    Box::pin(async_stream::stream! {
        yield Ok(StreamEvent::ContentDelta(text));
        yield Ok(StreamEvent::Finished(FinishReason::Stop));
    })
}

/// A tool that answers `output` and counts its runs.
struct Fixed {
    name: &'static str,
    output: &'static str,
    ran: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Fixed {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "A test tool."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        Ok(ToolResult::success(ctx.tool_call_id, self.output))
    }
}

/// A tool that answers only once every agent calling it is there at the same time.
struct Meet(Arc<Barrier>);

#[async_trait]
impl Tool for Meet {
    fn name(&self) -> &str {
        "meet"
    }
    fn description(&self) -> &str {
        "Waits for the others."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        self.0.wait().await;
        Ok(ToolResult::success(ctx.tool_call_id, "met"))
    }
}

/// A tool that never answers.
struct Hang;

#[async_trait]
impl Tool for Hang {
    fn name(&self) -> &str {
        "hang"
    }
    fn description(&self) -> &str {
        "Never ends."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        std::future::pending::<()>().await;
        Ok(ToolResult::failure(ctx.tool_call_id, "never"))
    }
}

struct Setup {
    _db: TestDb,
    app: Arc<App>,
    turn: Arc<Turn>,
    live: Arc<LiveRun>,
    registry: ToolRegistry,
    sent: Arc<AtomicUsize>,
}

async fn setup(meeting: usize) -> Setup {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let model: Model = "openai:test".parse().expect("a model name");
    let app = App::new(
        store,
        Arc::new(Fake),
        AgentLlmConfig::new(model.clone()),
        ServerTools::default(),
        ModelChoices::only(model.clone()),
    );
    let user = app
        .sign_in(&SecretKey::generate().public())
        .await
        .expect("signing in")
        .expect("a new key is never revoked")
        .user;
    let sent = Arc::new(AtomicUsize::new(0));
    let toolkit = Toolkit {
        app_tools: vec![Arc::new(Fixed {
            name: "GMAIL_SEND_EMAIL",
            output: "sent",
            ran: sent.clone(),
        })],
        send_file: Arc::new(Fixed {
            name: "send_file",
            output: "{}",
            ran: Arc::new(AtomicUsize::new(0)),
        }),
        rules: Rules::default(),
        hinted: HashSet::new(),
        said: ServerHints::default(),
        plain: vec![
            Arc::new(Meet(Arc::new(Barrier::new(meeting)))),
            Arc::new(Hang),
        ],
        firecrawl: None,
    };
    let live = Arc::new(LiveRun::new(CancellationToken::new()));
    let place = Place {
        user,
        run: Run {
            id: "run-1".to_owned(),
            session_id: Uuid::new_v4().to_string(),
            status: "running".to_owned(),
            scheduled: None,
        },
        chat: Uuid::new_v4(),
        live: live.clone(),
    };
    let choice = Choice {
        model: RoleModel {
            model,
            thinking: ReasoningLevel::Low,
        },
        routing: None,
    };
    let turn = Turn::new(app.clone(), place, toolkit, choice, None);
    let mut registry = ToolRegistry::new();
    registry.register(turn.tool());
    Setup {
        _db: db,
        app,
        turn,
        live,
        registry,
        sent,
    }
}

fn spawn(id: &str, task: &str) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: SPAWN_AGENT.to_owned(),
        arguments: json!({ "task": task }),
    }
}

/// The approval cards the turn showed, by query id.
fn cards(live: &LiveRun) -> Vec<String> {
    live.since(0)
        .into_iter()
        .filter_map(|event| match event.event {
            RunEvent::DeviceQuery {
                query_id,
                query: DeviceQuery::Approve { .. },
            } => Some(query_id),
            _ => None,
        })
        .collect()
}

/// How many calls the turn's agents started.
fn started(live: &LiveRun) -> usize {
    live.since(0)
        .into_iter()
        .filter(|event| matches!(event.event, RunEvent::ToolStarted { .. }))
        .count()
}

async fn card(live: &LiveRun) -> String {
    timeout(WAIT, async {
        loop {
            if let Some(card) = cards(live).pop() {
                return card;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the agent's call asks")
}

#[tokio::test]
async fn an_agent_does_its_task_and_its_calls_show_inside_its_step() {
    let setup = setup(1).await;
    let cancel = CancellationToken::new();

    let result = setup
        .registry
        .execute(&spawn("a1", "meet"), None, &cancel)
        .await;

    assert!(result.is_success(), "{}", result.output());
    assert_eq!(result.output(), "result: met");
    let steps: Vec<String> = setup
        .live
        .since(0)
        .into_iter()
        .filter_map(|event| match event.event {
            RunEvent::ToolStarted { call_id, .. } => Some(call_id),
            _ => None,
        })
        .collect();
    assert_eq!(steps.len(), 1);
    assert_eq!(agent_of_step(&steps[0]), Some("a1"));
    let shown: Value =
        serde_json::from_str(&setup.turn.shown("a1").expect("a record")).expect("JSON");
    assert_eq!(shown["type"], "agent");
    assert_eq!(shown["task"], "meet");
    assert_eq!(shown["status"], "done");
    assert_eq!(shown["steps"][0]["name"], "meet");
    assert_eq!(shown["steps"][0]["state"], "done");
}

#[tokio::test]
async fn agents_spawned_together_run_at_the_same_time() {
    let setup = setup(3).await;
    let cancel = CancellationToken::new();
    let calls = ["a1", "a2", "a3"].map(|id| spawn(id, "meet"));

    let results = timeout(
        WAIT,
        futures::future::join_all(
            calls
                .iter()
                .map(|call| setup.registry.execute(call, None, &cancel)),
        ),
    )
    .await
    .expect("every agent meets the others, so they all run at once");

    assert!(
        results
            .iter()
            .all(|result| result.output() == "result: met")
    );
}

#[tokio::test]
async fn stopping_the_turn_stops_its_agents_and_one_agent_stops_alone() {
    let setup = setup(1).await;
    let turn = CancellationToken::new();
    let first = spawn("a1", "hang");
    let second = spawn("a2", "hang");
    let stopped = setup.registry.execute(&first, None, &turn);
    let cancelled = setup.registry.execute(&second, None, &turn);
    tokio::pin!(stopped, cancelled);
    let both_started = async {
        while started(&setup.live) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        _ = timeout(WAIT, both_started) => {}
        _ = &mut stopped => panic!("the first agent ended by itself"),
        _ = &mut cancelled => panic!("the second agent ended by itself"),
    }

    assert!(setup.app.stop_agent("run-1", "a1"));
    let stopped = timeout(WAIT, stopped)
        .await
        .expect("the stopped agent ends");

    assert_eq!(stopped.output(), STOPPED);
    assert!(stopped.is_success());
    assert!(futures::poll!(&mut cancelled).is_pending());

    turn.cancel();
    let cancelled = timeout(WAIT, cancelled)
        .await
        .expect("stopping the turn ends it");

    assert!(!cancelled.is_success());
    assert!(!setup.app.stop_agent("run-1", "a2"));
    let shown: Value =
        serde_json::from_str(&setup.turn.shown("a1").expect("a record")).expect("JSON");
    assert_eq!(shown["status"], "stopped");
}

#[tokio::test]
async fn an_agents_acting_call_asks_the_user_in_the_turn() {
    let setup = setup(1).await;
    let user = setup.turn.user.id().to_owned();
    let cancel = CancellationToken::new();
    let allowed = spawn("a1", "send");
    let running = setup.registry.execute(&allowed, None, &cancel);
    tokio::pin!(running);

    let answering = async {
        let query = card(&setup.live).await;
        assert_eq!(agent_of_step(&query), Some("a1"));
        assert_eq!(setup.sent.load(Ordering::SeqCst), 0);
        assert!(
            setup
                .app
                .answer_agent_call("someone-else", &query, ApprovalDecision::Allow {}, false)
                .is_none()
        );
        let run = setup
            .app
            .answer_agent_call(&user, &query, ApprovalDecision::Allow {}, false)
            .expect("the call waits");
        assert_eq!(run.id, "run-1");
    };
    let (result, ()) = tokio::join!(running, answering);

    assert_eq!(result.output(), "result: sent");
    assert_eq!(setup.sent.load(Ordering::SeqCst), 1);

    let denied = spawn("a2", "send");
    let running = setup.registry.execute(&denied, None, &cancel);
    tokio::pin!(running);
    let answering = async {
        let query = timeout(WAIT, async {
            loop {
                if let Some(card) = cards(&setup.live).into_iter().find(|c| c.starts_with("a2")) {
                    return card;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the second agent asks");
        setup
            .app
            .answer_agent_call(&user, &query, ApprovalDecision::Deny {}, false)
            .expect("the call waits");
    };
    let (result, ()) = tokio::join!(running, answering);

    assert_eq!(result.output(), format!("result: {}", permissions::DENIED));
    assert_eq!(setup.sent.load(Ordering::SeqCst), 1);
}

/// The query id of the card agent `agent` shows, once it shows.
async fn card_of(live: &LiveRun, agent: &str) -> String {
    timeout(WAIT, async {
        loop {
            if let Some(card) = cards(live)
                .into_iter()
                .find(|card| agent_of_step(card) == Some(agent))
            {
                return card;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the agent's call asks")
}

#[tokio::test]
async fn a_message_sent_while_agents_ask_denies_every_card_and_goes_into_the_turn() {
    let setup = setup(1).await;
    setup.live.open_steering();
    let user = setup.turn.user.id().to_owned();
    let cancel = CancellationToken::new();
    let first = spawn("a1", "send");
    let second = spawn("a2", "send");
    let running = futures::future::join(
        setup.registry.execute(&first, None, &cancel),
        setup.registry.execute(&second, None, &cancel),
    );
    tokio::pin!(running);

    // One card shows at a time; the other agent waits behind it.
    let shown = tokio::select! {
        shown = card(&setup.live) => shown,
        _ = &mut running => panic!("the agents ended without asking"),
    };
    let mut taken = setup
        .app
        .steer_denying(&user, "run-1", &setup.live, "never mind".to_owned());
    let (one, two) = timeout(WAIT, running)
        .await
        .expect("both calls end without an answer on a card");

    let skipped = format!("result: {}", permissions::SKIPPED);
    assert_eq!(one.output(), skipped);
    assert_eq!(two.output(), skipped);
    assert_eq!(setup.sent.load(Ordering::SeqCst), 0);
    assert_eq!(
        cards(&setup.live),
        std::slice::from_ref(&shown),
        "no second card showed"
    );
    // A card answered too late finds nothing waiting.
    assert!(
        setup
            .app
            .answer_agent_call(&user, &shown, ApprovalDecision::Allow {}, false)
            .is_none()
    );
    // The message waits for the turn's next step.
    assert!(futures::poll!(&mut taken).is_pending());
    let steers = setup.live.take_steers();
    assert_eq!(steers.len(), 1);
    assert_eq!(steers[0].message, "never mind");
}

#[tokio::test]
async fn an_answer_and_a_message_at_once_settle_an_agents_call_once() {
    let setup = setup(1).await;
    setup.live.open_steering();
    let user = setup.turn.user.id().to_owned();
    let cancel = CancellationToken::new();
    let call = spawn("a1", "send");
    let running = setup.registry.execute(&call, None, &cancel);
    tokio::pin!(running);

    let query = tokio::select! {
        query = card_of(&setup.live, "a1") => query,
        _ = &mut running => panic!("the agent ended without asking"),
    };
    let start = Arc::new(std::sync::Barrier::new(2));
    let (app, live) = (setup.app.clone(), setup.live.clone());
    let allowing = {
        let (app, user, start) = (app.clone(), user.clone(), start.clone());
        std::thread::spawn(move || {
            start.wait();
            app.answer_agent_call(&user, &query, ApprovalDecision::Allow {}, false)
                .is_some()
        })
    };
    let steering = {
        let user = user.clone();
        std::thread::spawn(move || {
            start.wait();
            drop(app.steer_denying(&user, "run-1", &live, "never mind".to_owned()));
        })
    };
    let allowed = allowing.join().expect("the answer goes");
    steering.join().expect("the message goes");
    let result = timeout(WAIT, running).await.expect("the call ends");

    if allowed {
        assert_eq!(result.output(), "result: sent");
        assert_eq!(setup.sent.load(Ordering::SeqCst), 1);
    } else {
        assert_eq!(result.output(), format!("result: {}", permissions::SKIPPED));
        assert_eq!(setup.sent.load(Ordering::SeqCst), 0);
    }
}
