use super::*;
use crate::{
    agent::{decision::DecisionTool, models::ModelChoices},
    app::ServerTools,
    lock,
    routines::events::{
        self, AppEvent, DedupeKey, EventApp, EventKind, Settings, Source,
        limit::{self, LimitedRun},
    },
    store::{Store, TestDb},
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
    StreamEvent,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{sleep, timeout},
};

/// Keeps the messages and tools of every model call and always answers the same.
#[derive(Default)]
struct Recorder(Mutex<Vec<(String, Vec<String>)>>);

impl Recorder {
    fn calls(&self) -> Vec<(String, Vec<String>)> {
        lock(&self.0).clone()
    }
}

impl LlmProvider for Recorder {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let said: Vec<String> = request.messages.iter().map(|m| m.content.clone()).collect();
        let tools = request.tools.iter().map(|tool| tool.name.clone()).collect();
        lock(&self.0).push((said.join("\n"), tools));
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("Done.".to_owned()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

/// A decision model: a routine's event is one from Ana, and mail from the shop is not worth a triage.
async fn decisions() -> DecisionTool {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut data = Vec::new();

            while !data.ends_with(b"}") {
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).await.unwrap();
                assert!(read > 0);
                data.extend_from_slice(&buffer[..read]);
            }

            let request = String::from_utf8(data).unwrap();
            let (_, body) = request.split_once("\r\n\r\n").unwrap();
            let body: Value = serde_json::from_str(body).unwrap();
            let state = body["state"].as_str().unwrap();
            let answers: BTreeMap<String, Value> = body["questions"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(id, question)| {
                    let event = state
                        .lines()
                        .find(|line| line.starts_with(&format!("[#{id}]")))
                        .unwrap();
                    let of_routine = question.to_string().contains("routine below");
                    let yes = match of_routine {
                        true => event.contains("Ana"),
                        false => !event.contains("Shop"),
                    };
                    (id.clone(), json!({"noul": if yes { 0.95 } else { 0.05 }}))
                })
                .collect();
            let reply =
                json!({"id": "r", "model": "test", "answers": answers, "usage": {}}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    DecisionTool::new("private-test-key".into())
        .unwrap()
        .with_system_one_url(format!("{base}/api/v1/systemone"))
        .with_decisions_url(format!("{base}/api/alpha/decisions"))
}

async fn app(store: Store, brain: Arc<Recorder>) -> Arc<App> {
    let model = "openai:test".parse().unwrap();
    let models = ModelChoices::resolve(brain.as_ref(), model, Vec::new()).await;
    let app = App::new(
        store,
        brain,
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools {
            decision: Some(Arc::new(decisions().await)),
            ..ServerTools::default()
        },
        models,
    );
    events::start(
        &app,
        Settings {
            batch_window: Duration::ZERO,
            tick: Duration::from_millis(20),
            poll: false,
            ..Settings::default()
        },
    );
    app
}

fn mail(id: &str, from: &str) -> AppEvent {
    AppEvent {
        app: EventApp::Gmail,
        kind: EventKind::NewMail,
        key: DedupeKey::new(&["gmail", id]),
        summary: format!("From {from}: Hello"),
        detail: None,
        ids: json!({"message_id": id}),
        raw: Value::Null,
        source: Source::Poll,
        occurred: Utc::now(),
    }
}

async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    timeout(Duration::from_secs(10), async {
        while !done().await {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

#[tokio::test]
async fn an_event_starts_only_the_routine_that_waits_for_it() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let brain = Arc::new(Recorder::default());
    let app = app(store.clone(), brain.clone()).await;
    let alice = app
        .sign_in(&iroh::SecretKey::generate().public())
        .await
        .unwrap()
        .unwrap()
        .user;
    alice
        .create_cron("Mail from Ana", "event:mail", "Tell me what Ana wants.")
        .await
        .unwrap();
    // It has no time, so the scheduler never sees it.
    assert!(store.cron_jobs(None).await.unwrap().is_empty());
    assert!(store.armed_recurring_cron_jobs().await.unwrap().is_empty());

    // The shop's mail starts no agent at all: not the routine, not triage.
    events::submit(&app, alice.id(), mail("m1", "Shop")).await;
    until("the shop's mail is ignored", async || {
        alice.mail_verdict(EventApp::Gmail, "m1").await.unwrap() == Some(false)
    })
    .await;
    assert!(brain.calls().is_empty());

    // Nor does it use up the hourly limit, whose count is in the store.
    until("the triage is given back", async || {
        limits(&store, alice.id()).await == 0
    })
    .await;

    // Ana's starts the routine alone, which only reads.
    events::submit(&app, alice.id(), mail("m2", "Ana")).await;
    until("the routine ran", async || {
        alice
            .recent_cron_runs(5)
            .await
            .unwrap()
            .iter()
            .any(|run| run.finished_at.is_some())
    })
    .await;
    let turns: Vec<_> = brain
        .calls()
        .into_iter()
        .filter(|(said, _)| said.contains("Tell me what Ana wants."))
        .collect();
    assert!(!turns.is_empty());

    for (said, tools) in &turns {
        assert!(said.contains("From Ana: Hello") && said.contains(STARTED_BY));
        assert!(
            tools
                .iter()
                .all(|tool| !cron::CHANGING_TOOLS.contains(&tool.as_str()))
        );
    }

    assert!(
        brain
            .calls()
            .iter()
            .all(|(said, _)| !said.starts_with("You triage events"))
    );
    let woken = alice
        .events_in(EventState::Woken, Duration::ZERO, 10)
        .await
        .unwrap();
    assert_eq!(woken.len(), 1);
    app.shutdown().await;
}

async fn limits(store: &Store, user: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM event_agent_runs WHERE user_id=$1")
        .bind(user)
        .fetch_one(store.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn hourly_limits_outlive_a_restart() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let first = app(store.clone(), Arc::default()).await;
    let alice = first
        .sign_in(&iroh::SecretKey::generate().public())
        .await
        .unwrap()
        .unwrap()
        .user;
    let max = Settings::default().limits.wakes_per_hour;

    for _ in 0..max {
        assert!(limit::take(&first, alice.id(), LimitedRun::Wake).await);
    }

    for _ in 0..crate::memory::starters::STARTER_REFRESHES {
        assert!(alice.may_refresh_starters().await);
    }

    first.shutdown().await;
    let second = app(store.clone(), Arc::default()).await;
    assert!(!limit::take(&second, alice.id(), LimitedRun::Wake).await);
    let again = User::for_test(store.clone(), alice.id());
    assert!(!again.may_refresh_starters().await);
    // Each kind counts on its own, and one that did not start is free again.
    assert!(limit::take(&second, alice.id(), LimitedRun::Triage).await);
    limit::give_back(&second, alice.id(), LimitedRun::Wake).await;
    assert!(limit::take(&second, alice.id(), LimitedRun::Wake).await);
    assert!(!limit::take(&second, alice.id(), LimitedRun::Wake).await);

    sqlx::query("UPDATE event_agent_runs SET started_at = now() - interval '61 minutes'")
        .execute(store.pool())
        .await
        .unwrap();
    assert!(limit::take(&second, alice.id(), LimitedRun::Wake).await);
    second.shutdown().await;
}

#[test]
fn a_schedule_names_its_topic() {
    let trigger = EventTrigger(Topic::GithubCi);
    assert_eq!(trigger.to_string(), "event:github_ci");
    assert_eq!("event:github_ci".parse(), Ok(trigger));
    assert!("event:nothing".parse::<EventTrigger>().is_err());
    assert!(!EventTrigger::claims("0 9 * * *"));
}
