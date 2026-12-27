use super::*;
use crate::{
    agent::models::ModelChoices,
    api::peer,
    app::ServerTools,
    protocol::desktop::{DESKTOP_ALPN, Tree, Window},
    store::TestDb,
    tools::mac::{self, ALLOWED, Mac, MacTool},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider, ToolCall,
        ToolRegistry, tool::ToolResult,
    },
};
use iroh::{
    Endpoint, EndpointAddr, SecretKey,
    endpoint::ConnectionError,
    protocol::{AcceptError, ProtocolHandler, Router},
};
use serde_json::{Value, json};
use std::{collections::HashSet, future::Future, sync::Arc};
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(20);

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
        unreachable!("the desktop tests make no model calls")
    }
}

/// Hands each connection that dials in to the test, and holds it until it closes.
#[derive(Debug, Clone)]
struct Hand(mpsc::UnboundedSender<Connection>);

impl ProtocolHandler for Hand {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let _ = self.0.send(connection.clone());
        connection.closed().await;
        Ok(())
    }
}

/// A server endpoint that hands over the desktop connections it takes.
async fn server() -> (Router, mpsc::UnboundedReceiver<Connection>) {
    let (sender, connections) = mpsc::unbounded_channel();
    let endpoint = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the server's endpoint binds");
    let router = Router::builder(endpoint)
        .accept(DESKTOP_ALPN, Hand(sender))
        .spawn();
    (router, connections)
}

/// The Mac's side of a link: its endpoint and connection to `server`.
async fn dial(server: EndpointAddr, key: SecretKey) -> (Endpoint, Connection) {
    let endpoint = peer::bind_local(key, 0)
        .await
        .expect("the Mac's endpoint binds");
    let connection = endpoint
        .connect(server, DESKTOP_ALPN)
        .await
        .expect("the Mac dials the server");
    (endpoint, connection)
}

/// A fake Mac: answers every session it is given with `answer` and records the requests,
/// one list per session.
fn fake_mac(
    connection: Connection,
    answer: impl Fn(&Request) -> Reply + Send + 'static,
) -> tokio::task::JoinHandle<Vec<Vec<Request>>> {
    tokio::spawn(async move {
        let mut sessions = Vec::new();

        while let Ok((mut send, mut recv)) = connection.accept_bi().await {
            let mut requests = Vec::new();

            while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
                let reply = answer(&request);
                let ends = matches!(request, Request::End {}) || reply == (Reply::Stopped {});
                requests.push(request);

                if write_frame(&mut send, &reply).await.is_err() {
                    break;
                }

                if ends {
                    let _ = send.finish();
                    break;
                }
            }

            sessions.push(requests);
        }

        sessions
    })
}

fn done(detail: &str) -> Reply {
    Reply::Done {
        detail: detail.to_owned(),
    }
}

/// A Mac that does everything asked of it.
fn willing(request: &Request) -> Reply {
    match request {
        Request::Tree { .. } => Reply::Tree(Tree {
            app: "Notes".to_owned(),
            window: Some("Shopping".to_owned()),
            text: "[0] button \"New Note\"\n  [1] text field \"Body\"".to_owned(),
            elements: 2,
            truncated: false,
            table: None,
        }),
        Request::Windows {} => Reply::Windows {
            windows: vec![Window {
                app: "Notes".to_owned(),
                title: "Shopping".to_owned(),
                pid: 7,
                x: 0,
                y: 25,
                width: 800,
                height: 600,
            }],
        },
        Request::Click { .. } => done("pressed New Note"),
        _ => done(""),
    }
}

async fn run(registry: &ToolRegistry, id: &str, name: &str, args: Value) -> ToolResult {
    let call = ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments: args,
    };
    registry
        .execute(&call, None, &CancellationToken::new())
        .await
}

/// A turn's Mac tools on `connection`, with `approved` the call the user allowed, where the
/// user set every action to ask.
fn turn(connection: Connection, approved: Option<&str>) -> (Arc<Mac>, ToolRegistry) {
    turn_freeing(connection, approved, HashSet::new())
}

/// [`turn`] where the actions in `free` run without asking.
fn turn_freeing(
    connection: Connection,
    approved: Option<&str>,
    free: HashSet<MacTool>,
) -> (Arc<Mac>, ToolRegistry) {
    let mac = Arc::new(Mac {
        session: MacSession::new(connection, "add milk to my shopping note".to_owned()),
        files: None,
        approved: crate::apps::permissions::Approved::on_resume(approved.map(str::to_owned)),
        describer: None,
        free,
        told_chrome_setting: Default::default(),
        seen: Default::default(),
        risks_allowed: Default::default(),
    });
    let mut registry = ToolRegistry::new();
    mac::register(&mut registry, &mac, true);
    (mac, registry)
}

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
}

/// An app with a test database, serving iroh on this machine.
struct Linked {
    _db: TestDb,
    app: Arc<App>,
    router: Router,
}

impl Linked {
    async fn new() -> Self {
        let db = TestDb::new().await.expect("a test database");
        let store = db.store().await.expect("a store");
        let app = App::new(
            store,
            Arc::new(NoModel),
            AgentLlmConfig::new("openai:test".parse().expect("a model name")),
            ServerTools::default(),
            ModelChoices::only("openai:test".parse().expect("a model name")),
        );
        let endpoint = peer::bind_local(SecretKey::generate(), 0)
            .await
            .expect("the server's endpoint binds");
        let router = peer::serve(endpoint, axum::Router::new(), app.clone());
        Self {
            _db: db,
            app,
            router,
        }
    }
}

#[tokio::test]
async fn an_unknown_key_is_refused_and_gets_no_account() {
    let linked = Linked::new().await;
    let key = SecretKey::generate();
    let (_mac, connection) = dial(linked.router.endpoint().addr(), key.clone()).await;

    let ConnectionError::ApplicationClosed(closed) =
        within("the refusal", connection.closed()).await
    else {
        panic!("the server did not refuse the link");
    };
    assert_eq!(closed.error_code, VarInt::from_u32(REFUSED.0));
    assert!(
        linked
            .app
            .store
            .linked_sign_in(&key.public())
            .await
            .expect("the store reads")
            .is_none()
    );
}

#[tokio::test]
async fn the_allowed_call_alone_never_reaches_the_mac() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let (mac, registry) = turn(connection, Some("click-1"));
    // Allowed always: the turn starts allowed, and the resumed call still only allows.
    mac.session.allow();

    let resumed = run(&registry, "click-1", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(resumed.output(), ALLOWED);

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert!(sessions.is_empty(), "{sessions:?}");
}

/// The screen a look read, with a button that deletes for good.
fn settings_seen() -> Tree {
    Tree {
        app: "Settings".to_owned(),
        window: None,
        text: "  [0] button \"Delete account\"\n  [1] button \"Save\"".to_owned(),
        elements: 2,
        truncated: false,
        table: None,
    }
}

#[tokio::test]
async fn a_click_that_deletes_asks_even_in_an_allowed_turn_once() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let (mac, registry) = turn_freeing(
        connection,
        Some("click-2"),
        HashSet::from([MacTool::Click, MacTool::Type]),
    );
    mac.session.allow();
    *mac.seen.lock().unwrap() = Some(settings_seen());

    let saved = run(&registry, "click-1", "mac_click", json!({ "element": 1 })).await;
    assert_eq!(saved.output(), "pressed New Note");
    let asked = run(&registry, "click-0", "mac_click", json!({ "element": 0 })).await;
    assert!(asked.payload().is_some(), "deleting asks first");

    // The user said yes: the call resumes and allows it, and it runs.
    let resumed = run(&registry, "click-2", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(resumed.output(), ALLOWED);
    let clicked = run(&registry, "click-3", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(clicked.output(), "pressed New Note");

    // Secrets are never typed, and nothing asks.
    let typed = run(
        &registry,
        "type-1",
        "mac_type",
        json!({ "text": "security find-generic-password -w" }),
    )
    .await;
    assert!(typed.payload().is_none());
    assert!(typed.output().contains("Thingy never does this"));

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
}
