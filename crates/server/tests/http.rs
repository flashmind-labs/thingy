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
    app::{App, ServerTools},
    protocol::{Health, client::Client},
    push::Pulse,
    store::TestDb,
};
use tokio::time::timeout;

struct Harness {
    _db: TestDb,
    app: Arc<App>,
    apps: http::Local,
    _pulse: Pulse,
}

impl Harness {
    async fn new() -> Self {
        Self::start(false).await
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
        let _user = app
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
            _pulse: pulse,
        }
    }

    fn client(&self) -> Client {
        Client::new(self.apps.url(), phone()).expect("a client")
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
async fn released_apps_still_get_replies_to_retired_requests() {
    {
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

    {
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
