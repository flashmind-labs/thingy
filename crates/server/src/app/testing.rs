//! A test app with a database and iroh, and a fake Mac linked to it.

use crate::{
    account::user::User,
    agent::models::ModelChoices,
    api::peer,
    app::{App, ServerTools},
    protocol::desktop::{
        Access, DESKTOP_ALPN, Push, Reply, Request, Tree, read_frame, write_frame,
    },
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use iroh::{SecretKey, endpoint::Connection, protocol::Router};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

pub(crate) const WAIT: Duration = Duration::from_secs(30);

/// The model of tests that never run a turn.
pub(crate) struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}

pub(crate) struct Linked {
    pub _db: TestDb,
    pub app: Arc<App>,
    pub router: Router,
}

/// An app on `model` with `tools`, serving iroh on this machine.
pub(crate) async fn linked(model: Arc<dyn LlmProvider>, tools: ServerTools) -> Linked {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = App::new(
        store,
        model,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        tools,
        ModelChoices::only("openai:test".parse().expect("a model name")),
    );
    let endpoint = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the server's endpoint binds");
    let router = peer::serve(endpoint, axum::Router::new(), app.clone());
    Linked {
        _db: db,
        app,
        router,
    }
}

/// A linked Mac's user, its endpoint, and the requests it saw.
pub(crate) type FakeMac = (
    Arc<User>,
    iroh::Endpoint,
    tokio::task::JoinHandle<Vec<Request>>,
);

/// `dial_mac`, with a Mac that pushes `access` and waits for the server to take it.
pub(crate) async fn with_mac_access(linked: &Linked, access: Access) -> FakeMac {
    let (user, endpoint, connection) = dial_mac(linked).await;
    let mut push = connection.open_uni().await.expect("a push stream opens");
    write_frame(&mut push, &Push::Access(access))
        .await
        .expect("the access is pushed");
    push.finish().expect("the push stream finishes");
    timeout(WAIT, async {
        while linked.app.mac_of(user.id()).map(|mac| mac.access) != Some(access) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the server takes the access");
    (user, endpoint, tokio::spawn(serve(connection)))
}

pub(crate) async fn dial_mac(linked: &Linked) -> (Arc<User>, iroh::Endpoint, Connection) {
    dial_mac_as(linked, SecretKey::generate()).await
}

/// `dial_mac`, with the Mac's own `key`.
pub(crate) async fn dial_mac_as(
    linked: &Linked,
    key: SecretKey,
) -> (Arc<User>, iroh::Endpoint, Connection) {
    let user = linked
        .app
        .sign_in(&key.public())
        .await
        .expect("signing in")
        .expect("a new key is never revoked")
        .user;
    let endpoint = peer::bind_local(key, 0).await.expect("the Mac binds");
    let connection = endpoint
        .connect(linked.router.endpoint().addr(), DESKTOP_ALPN)
        .await
        .expect("the Mac dials");
    timeout(WAIT, async {
        while linked.app.mac_of(user.id()).is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the Mac links");
    (user, endpoint, connection)
}

async fn serve(connection: Connection) -> Vec<Request> {
    let mut seen = Vec::new();

    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
        while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
            let reply = match &request {
                Request::Tree { .. } => Reply::Tree(Tree {
                    app: "Notes".into(),
                    window: None,
                    text: "[1] button \"New Note\"\n[2] text field \"Body\"".into(),
                    elements: 2,
                    truncated: false,
                    table: None,
                }),
                _ => Reply::Done {
                    detail: "pressed it".into(),
                },
            };
            let ends = matches!(request, Request::End {});
            seen.push(request);

            if write_frame(&mut send, &reply).await.is_err() || ends {
                let _ = send.finish();
                break;
            }
        }
    }

    seen
}
