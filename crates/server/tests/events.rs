//! Account events through the whole pipeline: a trigger payload and a
//! polled GitHub notification are stored once and triaged by a sub-agent (a
//! stub that decides by the events' text). Only an inform marked now wakes
//! the main agent, a later one waits for the next wake, an ignore is only
//! logged, and a failed triage passes on just the urgent-looking events.

use async_trait::async_trait;
use chrono::{SecondsFormat, Utc};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider, Role,
    StreamEvent,
};
use iroh::SecretKey;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use thingy_server::{
    account::user::User,
    agent::models::ModelChoices,
    api::http::Local,
    app::{App, ServerTools, UserNotice},
    protocol::WebhookPost,
    push::Pulse,
    routines::events::{self, Settings, Topic, Urgency, Verdict},
    store::{EventState, NewWebhook, SignIn, StoredBody, TestDb},
};
use tokio::{
    sync::broadcast,
    time::{sleep, timeout},
};
use uuid::Uuid;

/// A model that plays both agents. As the triage agent it passes a review
/// request on now and a newsletter for later, fails on mail marked BROKEN or
/// a failed build, and ignores the rest. As the main agent it notifies on
/// what triage passed on and on a failed build handed over directly.
struct Brain;

/// What the triage stub writes about a review request.
const REVIEW_SUMMARY: &str = "Ana asked the user to review PR #42 on org/repo.";

#[async_trait]
impl LlmProvider for Brain {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let system = &request.messages[0].content;

        if system.starts_with("You keep the long-term memory")
            || system.starts_with("You keep the memory")
        {
            return text(r#"{"ops":[]}"#);
        }

        if system.starts_with("You name chats") {
            return text("Events");
        }

        if system.starts_with("You triage events") {
            return triage(&request);
        }

        let after_tool = request
            .messages
            .last()
            .is_some_and(|message| message.role == Role::Tool);
        if after_tool {
            return text("Ana asked you to review PR #42 on org/repo. Want me to review it?");
        }

        let asked: String = request
            .messages
            .iter()
            .filter(|message| message.role == Role::User)
            .map(|message| message.content.clone())
            .collect();
        if asked.contains("From your event triage agent") || asked.contains("ci failed") {
            return call("notify_user", json!({}));
        }

        text("Nothing here needs the user.")
    }
}

/// The triage stub's one call.
fn triage(request: &CompletionRequest) -> CompletionStream {
    let batch: String = request
        .messages
        .iter()
        .filter(|message| message.role == Role::User)
        .map(|message| message.content.clone())
        .collect();
    let id = first_id(&batch).unwrap_or(0);

    if batch.contains("BROKEN") || batch.contains("ci failed") {
        return text("I am not sure.");
    }

    if batch.contains("review requested") {
        return call(
            "inform_thingy",
            json!({"summary": REVIEW_SUMMARY, "why": "A person is waiting.", "urgency": "now", "refs": [id]}),
        );
    }

    if batch.contains("Newsletter") {
        return call(
            "inform_thingy",
            json!({"summary": "A newsletter came in.", "why": "The user reads it.", "urgency": "later", "refs": [id]}),
        );
    }

    call("ignore", json!({"reason": "Nothing the user needs."}))
}

fn text(reply: &str) -> CompletionStream {
    let reply = reply.to_owned();
    Box::pin(async_stream::stream! {
        yield Ok(StreamEvent::ContentDelta(reply));
        yield Ok(StreamEvent::Finished(FinishReason::Stop));
    })
}

fn call(name: &str, arguments: Value) -> CompletionStream {
    let name = name.to_owned();
    Box::pin(async_stream::stream! {
        yield Ok(StreamEvent::ToolCallStart { index: 0, id: Uuid::new_v4().to_string(), name });
        yield Ok(StreamEvent::ToolCallDelta { index: 0, arguments: arguments.to_string() });
        yield Ok(StreamEvent::Finished(FinishReason::ToolCalls));
    })
}

/// The first `[#id]` in the woken message.
fn first_id(text: &str) -> Option<i64> {
    let start = text.find("[#")? + 2;
    let digits: String = text[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

struct Harness {
    _db: TestDb,
    app: Arc<App>,
    alice: Arc<User>,
    bob: Arc<User>,
}

impl Harness {
    async fn new() -> Self {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let (alice, bob) = (SecretKey::generate(), SecretKey::generate());
        let model = "openai:test".parse().unwrap();
        let models = ModelChoices::resolve(&Brain, model, Vec::new()).await;
        let app = App::new(
            store.clone(),
            Arc::new(Brain),
            AgentLlmConfig::new("openai:test".parse().unwrap()),
            ServerTools::default(),
            models,
        );
        events::start(
            &app,
            Settings {
                batch_window: Duration::ZERO,
                webhook_window: Duration::ZERO,
                tick: Duration::from_millis(20),
                digest_after: Duration::ZERO,
                sweep_every: Duration::from_millis(100),
                poll: false,
                ..Settings::default()
            },
        );
        let alice = app
            .sign_in(&alice.public())
            .await
            .unwrap()
            .expect("the first key owns the server")
            .user;
        // Another account in the same database, which must not see alice's events.
        let SignIn::Account { account, .. } = store.sign_in(&bob.public()).await.unwrap() else {
            panic!("a new key is never revoked");
        };
        let bob = app.user_for(&account);
        Self {
            _db: db,
            app,
            alice,
            bob,
        }
    }
}

/// A Composio V3 trigger payload for a new Gmail message to `user`.
fn gmail_trigger(user: &str, id: &str, sender: &str, subject: &str) -> Value {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    json!({
        "id": format!("log_{id}"),
        "timestamp": now,
        "type": "composio.trigger.message",
        "metadata": {
            "log_id": format!("log_{id}"),
            "trigger_slug": "GMAIL_NEW_GMAIL_MESSAGE",
            "trigger_id": "ti_1",
            "connected_account_id": "ca_1",
            "auth_config_id": "ac_1",
            "user_id": user
        },
        "data": {
            "message_id": id,
            "thread_id": format!("t_{id}"),
            "sender": sender,
            "subject": subject,
            "label_ids": ["INBOX", "UNREAD"],
            "message_timestamp": now
        }
    })
}

/// The next notice with a title, the kind a finished woken run sends.
async fn next_notice(notices: &mut broadcast::Receiver<UserNotice>) -> UserNotice {
    timeout(Duration::from_secs(20), async {
        loop {
            let notice = notices.recv().await.expect("the notices go on");

            if !notice.notice.title.is_empty() {
                return notice;
            }
        }
    })
    .await
    .expect("a notice arrives")
}

/// Waits until `user` has `count` events in `state`. Polls the store,
/// because the pipeline gives no signal when it moves events on.
async fn events_in(user: &User, state: EventState, count: usize) -> Vec<i64> {
    timeout(Duration::from_secs(20), async {
        loop {
            let rows = user.events_in(state, Duration::ZERO, 50).await.unwrap();

            if rows.len() >= count {
                return rows.iter().map(|row| row.id).collect();
            }

            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{count} events reach {state:?}"))
}

/// The verdict and urgency logged for event `id`.
async fn verdict_of(user: &User, id: i64) -> (Verdict, Option<Urgency>, bool) {
    let recent = user
        .recent_events(Utc::now() - chrono::Duration::hours(1), 50)
        .await
        .unwrap();
    let event = recent
        .iter()
        .find(|recent| recent.event.id == id)
        .expect("the event is listed");
    let triage = event.triage.as_ref().expect("the event was triaged");
    (triage.verdict, triage.urgency, triage.delivered)
}

#[tokio::test]
async fn inbound_webhooks_flow_through_events_and_land_as_alerts() {
    let h = Harness::new().await;
    let mut notices = h.app.notifications.subscribe();
    let alice = &h.alice;
    let local = Local::start(h.app.clone(), &SecretKey::generate(), Pulse::manual())
        .await
        .expect("local http starts");
    let _ = thingy_proto::https::crypto_provider().install_default();
    let http = reqwest::Client::new();

    // 1. Prompted webhook: wakes directly in a hidden alert session, deduplicates
    // retries by delivery id, and keeps trusted instructions out of stored event text.
    let deploys = h
        .app
        .store
        .create_webhook(
            alice.id(),
            NewWebhook {
                name: "Deploys",
                secret: None,
                custom_domain: None,
                prompt: Some("Summarize failed builds"),
                bot_id: None,
                post: None,
                chat_id: None,
            },
        )
        .await
        .unwrap();
    let deploy_url = format!("{}/webhooks/{}", local.url(), deploys.token);

    for _ in 0..2 {
        let res = http
            .post(&deploy_url)
            .header("webhook-id", "deploy-1")
            .json(&json!({"event": "ci failed"}))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 202);
    }

    let notice = next_notice(&mut notices).await;
    let alert_chat = Uuid::parse_str(&notice.notice.session_id).expect("an alert session");
    let alerts = alice.alerts().await.unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].chat, alert_chat);
    assert_eq!(alerts[0].source, "Webhooks");
    assert!(alice.chats().await.unwrap().is_empty());

    let woken = events_in(alice, EventState::Woken, 1).await;
    let recent = alice
        .recent_events(Utc::now() - chrono::Duration::hours(1), 10)
        .await
        .unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].event.id, woken[0]);
    assert!(
        recent[0]
            .event
            .detail
            .as_deref()
            .is_none_or(|detail| !detail.contains("Summarize failed builds")),
        "trusted webhook prompt must stay out of stored event detail"
    );

    // 2. Unprompted webhook: enters event triage and wakes as an alert on urgent verdicts.
    let github = h
        .app
        .store
        .create_webhook(
            alice.id(),
            NewWebhook {
                name: "GitHub",
                secret: None,
                custom_domain: None,
                prompt: None,
                bot_id: None,
                post: None,
                chat_id: None,
            },
        )
        .await
        .unwrap();
    let github_url = format!("{}/webhooks/{}", local.url(), github.token);
    let res = http
        .post(&github_url)
        .header("webhook-id", "gh-1")
        .json(&json!({"event": "review requested"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);

    next_notice(&mut notices).await;
    let triaged_ids = events_in(alice, EventState::Triaged, 1).await;
    assert_eq!(
        verdict_of(alice, triaged_ids[0]).await,
        (Verdict::Inform, Some(Urgency::Now), true)
    );
    assert_eq!(alice.alerts().await.unwrap().len(), 2);

    // 3. Turning the webhooks topic off drops new deliveries before waking or triaging.
    alice.set_event_topic(Topic::Webhooks, false).await.unwrap();
    let res = http
        .post(&deploy_url)
        .header("webhook-id", "deploy-off")
        .json(&json!({"event": "ci failed"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);
    assert_eq!(
        alice
            .recent_events(Utc::now() - chrono::Duration::hours(1), 10)
            .await
            .unwrap()
            .len(),
        2
    );

    // 4. A webhook that posts to one chat: no run, no event, a retry posts once, and
    // the outside text is marked as someone else's.
    alice.set_event_topic(Topic::Webhooks, true).await.unwrap();
    let slack = h
        .app
        .store
        .create_webhook(
            alice.id(),
            NewWebhook {
                name: "Alerts",
                secret: None,
                custom_domain: None,
                prompt: None,
                bot_id: None,
                post: Some(WebhookPost::SameChat),
                chat_id: None,
            },
        )
        .await
        .unwrap();
    let slack_url = format!("{}/webhooks/{}", local.url(), slack.token);
    let calls = [
        ("a", r#"{"text":"**Disk** is full"}"#),
        ("a", r#"{"text":"**Disk** is full"}"#),
        ("b", r#"{"host":"build-box","load":9}"#),
        ("c", "# Deploy done"),
    ];
    for (delivery, body) in calls {
        let res = http
            .post(&slack_url)
            .header("webhook-id", delivery)
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 202);
    }

    let mut chats = Vec::new();
    for _ in 0..3 {
        chats.push(next_notice(&mut notices).await.notice.session_id);
    }
    assert!(chats.iter().all(|chat| *chat == chats[0]), "one chat");
    let chat = Uuid::parse_str(&chats[0]).unwrap();
    let listed = alice.chats().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "Alerts");

    let posted: Vec<(String, bool)> = h
        .app
        .store
        .chat_messages(chat)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|message| match message.body {
            StoredBody::Assistant { content } => Some((content, message.copied)),
            _ => None,
        })
        .collect();
    assert_eq!(
        posted,
        [
            ("**Disk** is full".to_owned(), true),
            (
                "```json\n{\n  \"host\": \"build-box\",\n  \"load\": 9\n}\n```".to_owned(),
                true
            ),
            ("# Deploy done".to_owned(), true),
        ]
    );
    assert_eq!(
        alice
            .recent_events(Utc::now() - chrono::Duration::hours(1), 10)
            .await
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn a_trigger_on_one_users_channel_never_reaches_another() {
    let h = Harness::new().await;
    let ana = "Ana <ana@example.com>";

    // Bob's own Composio project names alice: nothing is stored for either.
    let forged = gmail_trigger(h.alice.external_id(), "m1", ana, "Lunch");
    events::deliver(&h.app, &h.bob, &forged).await;
    // His own mail, sent after it, does come through.
    let own = gmail_trigger(h.bob.external_id(), "m2", ana, "Lunch");
    events::deliver(&h.app, &h.bob, &own).await;
    events_in(&h.bob, EventState::Triaged, 1).await;

    let since = Utc::now() - chrono::Duration::hours(1);
    assert_eq!(h.bob.recent_events(since, 10).await.unwrap().len(), 1);
    assert!(h.alice.recent_events(since, 10).await.unwrap().is_empty());
}
