//! The apps' HTTP end to end: a client on a real socket calls requests and
//! follows its events stream, over TCP and over iroh.

use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
use std::{sync::Arc, time::Duration};
use thingy_server::{
    agent::models::ModelChoices,
    api::{http, peer},
    app::{App, Reach, ServerTools, UserNotice},
    protocol::{
        AckNotice, AppEvent, Health, ListSessions, Notice,
        client::{Client, Events},
    },
    push::Pulse,
    store::TestDb,
};
use tokio::time::timeout;

/// These tests never run a model turn.
struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("the HTTP tests make no model calls")
    }
}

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
async fn a_request_over_http_gets_its_reply() {
    let h = Harness::new().await;
    let c = h.client();
    c.call(&Health {}).await.expect("health answers");
    let sessions = c.call(&ListSessions {}).await.expect("sessions answer");
    assert!(sessions.is_empty());
    assert!(
        !c.server_info().await.expect("server info").login,
        "a server without [login] says so"
    );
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
async fn the_events_stream_delivers_a_notice() {
    let h = Harness::new().await;
    let c = h.client();
    let mut events = c.events(None).await.expect("the stream opens");
    opened(&mut events).await;
    h.notify("Tea is ready");
    let (id, title) = next_notice(&mut events).await;
    assert_eq!(title, "Tea is ready");
    c.call(&AckNotice { id }).await.expect("the ack is taken");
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
async fn open_streams_get_heartbeats() {
    let h = Harness::new().await;
    let c = h.client();
    let mut events = c.events(None).await.expect("the stream opens");
    opened(&mut events).await;

    for _ in 0..2 {
        h.pulse.beat();
        assert!(matches!(next(&mut events).await, AppEvent::Heartbeat {}));
    }
}

#[tokio::test]
async fn a_request_over_iroh_gets_its_reply() {
    let h = Harness::with_iroh().await;
    let c = h.iroh_client().await;
    c.call(&Health {}).await.expect("health answers");
    let sessions = c.call(&ListSessions {}).await.expect("sessions answer");
    assert!(sessions.is_empty());

    let server = h.apps.iroh_addr().expect("the server has an endpoint").id;
    assert_eq!(c.server_id().await.expect("server info"), server);
    assert!(c.base().starts_with(&format!("iroh:{server}")));
}

#[tokio::test]
async fn requests_over_iroh_run_side_by_side() {
    let h = Harness::with_iroh().await;
    let c = h.iroh_client().await;
    let calls = (0..16).map(|_| c.call(&ListSessions {}));

    for sessions in futures::future::join_all(calls).await {
        assert!(sessions.expect("sessions answer").is_empty());
    }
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
async fn a_duplex_over_iroh_sends_frames_both_ways() {
    use thingy_server::protocol::{AttachTerminal, TerminalEvent, TerminalState};
    use uuid::Uuid;

    let h = Harness::with_iroh().await;
    let c = h.iroh_client().await;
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
    // The router holds the endpoint, and with it the port.
    drop(serving);
    let endpoint = peer::bind_local(key, port)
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
