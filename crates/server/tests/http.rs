//! The apps' HTTP end to end: a client on a real socket calls requests and
//! follows its events stream, over TCP and over iroh.

mod common;

use common::NoModel;
use flashmind::types::AgentLlmConfig;
use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
use std::{sync::Arc, time::Duration};
use thingy_server::{
    agent::models::ModelChoices,
    api::{http, peer},
    app::{App, Reach, ServerTools, UserNotice},
    protocol::{
        AckNotice, AppEvent, CreateWebhook, GetCustomInstructions, Health, ListSessions,
        ListWebhookCalls, Notice, SecretText, SetCustomInstructions, UpdateWebhook,
        WebhookCallOutcome,
        client::{Client, Events},
    },
    push::Pulse,
    store::TestDb,
};
use tokio::time::timeout;

struct Harness {
    _db: TestDb,
    app: Arc<App>,
    apps: http::Local,
    pulse: Pulse,
    /// The account `phone()` signs into.
    user: String,
}

impl Harness {
    async fn new() -> Self {
        Self::start(false).await
    }

    /// A server that also answers over iroh, on this machine only.
    async fn with_iroh() -> Self {
        Self::start(true).await
    }

    async fn start(iroh: bool) -> Self {
        let db = TestDb::new().await.expect("test database");
        let store = db.store().await.expect("test store");
        let app = App::new(
            store,
            Arc::new(NoModel),
            AgentLlmConfig::new("openai:test".parse().expect("a valid model")),
            ServerTools::default(),
            ModelChoices::only("openai:test".parse().expect("a valid model")),
        );
        let pulse = Pulse::manual();
        let key = SecretKey::generate();
        let apps = match iroh {
            true => http::Local::start_with_iroh(app.clone(), &key, pulse.clone()).await,
            false => http::Local::start(app.clone(), &key, pulse.clone()).await,
        }
        .expect("the apps' HTTP starts");
        let user = app
            .sign_in(&phone().public())
            .await
            .expect("signing in")
            .expect("a new key is never revoked")
            .user
            .id()
            .to_owned();
        Self {
            _db: db,
            app,
            apps,
            pulse,
            user,
        }
    }

    fn client(&self) -> Client {
        Client::new(self.apps.url(), phone()).expect("a client")
    }

    /// A client that dials the server's iroh endpoint.
    async fn iroh_client(&self) -> Client {
        let server = self.apps.iroh_addr().expect("the server has an endpoint");
        iroh_client(server).await
    }

    fn notify(&self, title: &str) {
        let notice = UserNotice {
            user: self.user.clone(),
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
        self.app
            .notifications
            .send(notice)
            .expect("the notice log listens");
    }
}

fn phone() -> SecretKey {
    SecretKey::from_bytes(&[3; 32])
}

/// The phone's client of the iroh endpoint at `server`, from an endpoint
/// with no relays and no lookups: it has `server`'s addresses and no more.
async fn iroh_client(server: EndpointAddr) -> Client {
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(phone())
        .bind()
        .await
        .expect("the client's endpoint binds");
    Client::with_endpoint(endpoint, server, phone())
}

async fn next(events: &mut Events) -> AppEvent {
    timeout(Duration::from_secs(20), events.next())
        .await
        .expect("an event in time")
        .expect("the stream reads")
        .expect("the stream stays open")
}

/// Reads the `Resume` and `Updated` a stream opens with; returns where it
/// resumes from.
async fn opened(events: &mut Events) -> i64 {
    let AppEvent::Resume { after } = next(events).await else {
        panic!("a stream opens with Resume");
    };
    assert!(matches!(next(events).await, AppEvent::Updated { .. }));
    after
}

/// The id and title of the next notice, skipping updates.
async fn next_notice(events: &mut Events) -> (i64, String) {
    loop {
        match next(events).await {
            AppEvent::Notice { id, notice } => return (id, notice.title),
            AppEvent::Updated { .. } => {}
            other => panic!("expected a notice, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn website_sign_in_is_not_available_to_the_owner_or_a_stranger() {
    use thingy_server::protocol::{ApiError, CompleteLogin, SecretText, StartLogin};

    let h = Harness::new().await;
    let stranger = Client::new(h.apps.url(), SecretKey::generate()).expect("a client");

    for client in [h.client(), stranger] {
        let start = StartLogin {
            device: "Mac".into(),
        };
        let complete = CompleteLogin {
            token: SecretText::new("a.b"),
        };
        let errors = [
            client.call(&start).await.expect_err("no sign-in"),
            client.call(&complete).await.expect_err("no sign-in"),
        ];

        for error in errors {
            let error = error.downcast::<ApiError>().expect("an API error");
            assert!(
                matches!(&error, ApiError::BadRequest { message } if message.contains("not available")),
                "{error:?}"
            );
        }
    }
}

#[tokio::test]
async fn machine_requests_keep_their_compatibility_replies() {
    use thingy_server::protocol::{
        AddMachineOverSsh, ApiError, CancelWork, CodexLoginState, GetCodexLogin, GetNodeToken,
        ListAgentHosts, ListAgentSessions, ListAllTerminals, ListCustomAgents, ListMachines,
        ListQuestions, ListWork, RevokeNodeToken,
    };
    use uuid::Uuid;

    let h = Harness::new().await;
    let c = h.client();
    assert!(c.call(&ListMachines {}).await.unwrap().is_empty());
    assert!(c.call(&ListAgentHosts {}).await.unwrap().is_empty());
    assert!(c.call(&ListAgentSessions {}).await.unwrap().is_empty());
    assert!(c.call(&ListAllTerminals {}).await.unwrap().is_empty());
    assert!(
        c.call(&ListWork {
            session_id: Uuid::nil()
        })
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        c.call(&ListQuestions {
            session_id: Uuid::nil()
        })
        .await
        .unwrap()
        .is_empty()
    );
    let error = c
        .call(&ListCustomAgents {
            machine_id: "unknown".into(),
            folder: "/srv/project".into(),
        })
        .await
        .unwrap_err()
        .downcast::<ApiError>()
        .unwrap();
    assert_eq!(
        error,
        ApiError::bad_request("Machines are reached through a desktop now.")
    );

    let missing = c
        .call(&GetNodeToken {
            token: "unused".into(),
        })
        .await
        .unwrap_err()
        .downcast::<ApiError>()
        .unwrap();
    assert_eq!(missing, ApiError::NotFound {});
    c.call(&RevokeNodeToken {
        token: "unused".into(),
    })
    .await
    .unwrap();
    let missing = c
        .call(&CancelWork {
            session_id: Uuid::nil(),
            id: "unknown".into(),
        })
        .await
        .unwrap_err()
        .downcast::<ApiError>()
        .unwrap();
    assert_eq!(missing, ApiError::NotFound {});
    assert_eq!(
        c.call(&GetCodexLogin {
            machine_id: "unknown".into(),
            task: 0
        })
        .await
        .unwrap(),
        CodexLoginState::Gone {},
    );
    let ssh = c
        .call(&AddMachineOverSsh {
            machine_id: "unknown".into(),
            target: "user@host".into(),
            search: String::new(),
        })
        .await
        .unwrap();
    assert_eq!(ssh.machine_id, None);
    assert!(ssh.system.is_empty());
    assert!(ssh.output.is_empty());
    assert_eq!(
        ssh.error,
        "Adding a machine over SSH was removed. Add machines from a desktop."
    );
}

#[tokio::test]
async fn a_retired_terminal_stream_ends_offline() {
    use thingy_server::protocol::{AttachTerminal, TerminalEvent, TerminalState};
    use uuid::Uuid;

    let h = Harness::new().await;
    let c = h.client();
    let (_up, mut replies) = c
        .duplex(&AttachTerminal {
            id: Uuid::nil(),
            from: 0,
            cols: 80,
            rows: 24,
        })
        .await
        .unwrap();
    assert_eq!(
        replies.next().await.unwrap(),
        Some(TerminalEvent::Ended {
            state: TerminalState::Offline {}
        }),
    );
    assert_eq!(replies.next().await.unwrap(), None);
}

#[tokio::test]
async fn a_stream_opened_again_resumes_after_the_last_notice() {
    let h = Harness::new().await;
    let c = h.client();
    let mut events = c.events(None).await.expect("the stream opens");
    opened(&mut events).await;
    h.notify("first");
    let (first, _) = next_notice(&mut events).await;
    drop(events);

    // Sent while the app is away, read when it comes back.
    h.notify("while away");
    h.notify("also away");
    let mut events = c.events(Some(first)).await.expect("the stream opens again");
    assert_eq!(opened(&mut events).await, first);
    assert_eq!(next_notice(&mut events).await.1, "while away");
    let (last, title) = next_notice(&mut events).await;
    assert_eq!(title, "also away");

    // From now, it waits for what is new: nothing old comes again.
    let mut events = c.events(None).await.expect("the stream opens again");
    assert_eq!(opened(&mut events).await, last);
    h.notify("new");
    assert_eq!(next_notice(&mut events).await.1, "new");
}

#[tokio::test]
async fn a_request_over_iroh_gets_its_reply() {
    let h = Harness::with_iroh().await;
    let c = h.iroh_client().await;
    c.call(&Health {}).await.expect("health answers");
    let sessions = c.call(&ListSessions {}).await.expect("sessions answer");
    assert!(sessions.is_empty());

    // Long enough to come compressed.
    let text = "Reply in short sentences.\n".repeat(200).trim().to_owned();
    let saved = c.call(&SetCustomInstructions { text: text.clone() }).await;
    assert_eq!(saved.expect("the instructions are saved"), text);
    let read = c.call(&GetCustomInstructions {}).await;
    assert_eq!(read.expect("the instructions answer"), text);

    let server = h.apps.iroh_addr().expect("the server has an endpoint").id;
    assert_eq!(c.server_id().await.expect("server info"), server);
    assert!(c.base().starts_with(&format!("iroh:{server}")));
}

#[tokio::test]
async fn the_events_stream_over_iroh_delivers_notices_and_heartbeats() {
    let h = Harness::with_iroh().await;
    let c = h.iroh_client().await;
    let mut events = c.events(None).await.expect("the stream opens");
    opened(&mut events).await;
    h.notify("Tea is ready");
    let (id, title) = next_notice(&mut events).await;
    assert_eq!(title, "Tea is ready");
    // A call while the stream stays open, on the same connection.
    c.call(&AckNotice { id }).await.expect("the ack is taken");

    h.pulse.beat();
    assert!(matches!(next(&mut events).await, AppEvent::Heartbeat {}));
    h.notify("Still here");
    assert_eq!(next_notice(&mut events).await.1, "Still here");
}

#[tokio::test]
async fn an_iroh_client_connects_again_after_the_server_restarts() {
    let h = Harness::new().await;
    let key = SecretKey::generate();
    let service = http::service(h.app.clone(), &key, Pulse::manual())
        .await
        .expect("the service starts");
    let endpoint = peer::bind_local(key.clone(), 0)
        .await
        .expect("the server's endpoint binds");
    let server = endpoint.addr();
    let port = server
        .ip_addrs()
        .next()
        .expect("a local endpoint has an address")
        .port();
    let serving = peer::serve(endpoint, service.clone(), h.app.clone());
    let c = iroh_client(server).await;
    c.call(&Health {}).await.expect("health answers");

    serving.shutdown().await.expect("the server stops");
    // The router holds the endpoint, and with it the port. iroh's tasks let
    // go of the socket a moment after that.
    drop(serving);
    let endpoint = timeout(Duration::from_secs(10), async {
        loop {
            match peer::bind_local(key.clone(), port).await {
                Ok(endpoint) => break endpoint,
                Err(_) => tokio::task::yield_now().await,
            }
        }
    })
    .await
    .expect("the same port binds again");
    let _serving = peer::serve(endpoint, service, h.app.clone());

    // A request sent before the client hears of the close fails; one after
    // it connects again.
    timeout(Duration::from_secs(20), async {
        while c.call(&Health {}).await.is_err() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the client reaches the restarted server");
}

#[tokio::test]
async fn a_webhook_logs_its_calls_for_seven_days() {
    let h = Harness::new().await;
    let c = h.client();
    let made = c
        .call(&CreateWebhook {
            name: "Deploys".into(),
            custom_domain: None,
            secret: Some(SecretText::new("fake-secret")),
            generate_secret: false,
            prompt: None,
            chat_id: None,
            post: None,
            bot_id: None,
        })
        .await
        .expect("the webhook is made")
        .webhook;
    let read = ListWebhookCalls {
        webhook: made.id.clone(),
        before: None,
    };

    let url = format!("{}{}", h.apps.url(), made.url);
    let _ = thingy_proto::https::crypto_provider().install_default();
    let http = reqwest::Client::new();
    let post = |secret: &'static str| {
        http.post(&url)
            .header("CF-Connecting-IP", "203.0.113.7")
            .header("User-Agent", "Deployer/1.0")
            .header("X-Webhook-Secret", secret)
            .body(r#"{"type": "deploy.failed"}"#)
            .send()
    };

    assert_eq!(post("wrong").await.expect("an answer").status(), 401);
    assert_eq!(post("fake-secret").await.expect("an answer").status(), 202);
    c.call(&UpdateWebhook {
        id: made.id.clone(),
        name: None,
        custom_domain: None,
        clear_custom_domain: false,
        secret: None,
        clear_secret: false,
        prompt: None,
        clear_prompt: false,
        post: None,
        chat_id: None,
        clear_post: false,
        bot_id: None,
        clear_bot: false,
        enabled: Some(false),
    })
    .await
    .expect("the webhook is switched off");
    assert_eq!(post("fake-secret").await.expect("an answer").status(), 404);

    let log = c.call(&read).await.expect("the log answers");
    let outcomes: Vec<_> = log.calls.iter().map(|call| call.outcome).collect();
    assert_eq!(
        outcomes,
        [
            WebhookCallOutcome::Off,
            WebhookCallOutcome::Accepted,
            WebhookCallOutcome::BadSignature
        ]
    );
    assert!(!log.more);
    for call in &log.calls {
        assert_eq!(call.address.as_deref(), Some("203.0.113.7"));
        assert_eq!(call.agent.as_deref(), Some("Deployer/1.0"));
        assert_eq!(call.event.as_deref(), Some("deploy.failed"));
    }
    assert_eq!(log.calls[0].payload, None);
    assert_eq!(
        log.calls[1].payload.as_deref(),
        Some(r#"{"type": "deploy.failed"}"#)
    );
    assert_eq!(log.calls[2].payload, None);

    // Another account does not read it.
    let others = h.app.store.webhook_calls("bob", &made.id, None).await;
    assert!(others.expect("the log is looked up").is_none());

    // Two calls grow old: one is a week old, the other nearly.
    let mut db = h._db.connection().await.expect("a connection");
    for (call, age) in [
        (&log.calls[2], "7 days"),
        (&log.calls[1], "6 days 23 hours"),
    ] {
        sqlx::query("UPDATE webhook_calls SET at = now() - $2::text::interval WHERE id = $1")
            .bind(call.id)
            .bind(age)
            .execute(&mut db)
            .await
            .expect("the call is older");
    }
    let left = c.call(&read).await.expect("the log answers");
    assert_eq!(left.calls.len(), 2);
    assert_eq!(h.app.store.purge_webhook_calls().await.expect("a purge"), 1);

    // A log longer than a page comes in parts, each call once.
    sqlx::query(
        "INSERT INTO webhook_calls (webhook_id, outcome)
         SELECT $1, 'accepted' FROM generate_series(1, 60)",
    )
    .bind(&made.id)
    .execute(&mut db)
    .await
    .expect("more calls");
    let first = c.call(&read).await.expect("the log answers");
    assert!(first.more);
    let last = first.calls.last().expect("a full page").id;
    let rest = c
        .call(&ListWebhookCalls {
            webhook: made.id,
            before: Some(last),
        })
        .await
        .expect("the older calls answer");
    assert!(!rest.more);
    assert_eq!(first.calls.len() + rest.calls.len(), 62);
    assert!(rest.calls.iter().all(|call| call.id < last));
}

#[tokio::test]
async fn direct_edit_image_bypasses_chat_llm_and_drops_empty_failed_sessions() {
    use thingy_server::protocol::{ApiError, EditImage, ImageEditBox};
    use uuid::Uuid;

    let h = Harness::new().await;
    let client = h.client();
    let session_id = Uuid::new_v4();

    // `Harness::new()` uses `NoModel` (which panics if any chat LLM completion is called).
    // Without a media provider key, `EditImage` fails cleanly without invoking the chat LLM
    // and leaves no empty session behind.
    let error = client
        .call(&EditImage {
            session_id,
            request_id: Uuid::new_v4(),
            base_file_id: None,
            base_image: Some(
                "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
                    .into(),
            ),
            guide_image: None,
            user_message: "- Red box: Brighten".into(),
            prompt: "Edit image 1: Brighten".into(),
            model: None,
            size: None,
            edit_boxes: vec![ImageEditBox {
                ymin: 100,
                xmin: 100,
                ymax: 500,
                xmax: 500,
            }],
            edit_polygons: Vec::new(),
            crop_edit: true,
            name: None,
            mentions: Vec::new(),
            bot_id: None,
            reference_file_id: None,
            reference_image: None,
            expand_padding: None,
            extra_models: Vec::new(),
        })
        .await
        .expect_err("no media service key configured");
    let api_error = error.downcast::<ApiError>().expect("an API error");
    assert!(
        matches!(api_error, ApiError::BadRequest { .. }),
        "{api_error:?}"
    );

    let sessions = client
        .call(&ListSessions {})
        .await
        .expect("listing sessions succeeds");
    assert!(
        sessions.is_empty(),
        "failed direct image edit must not leave an empty chat session: {sessions:?}"
    );
}
