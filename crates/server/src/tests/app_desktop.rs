use super::*;
use crate::{
    account::user::User,
    agent::models::ModelChoices,
    api::peer,
    app::ServerTools,
    protocol::desktop::{
        DESKTOP_ALPN, ElementRef, MacFile, MouseButton, Page, Permission, Tab, TabId, TableId,
        Target, Tree, Window, Work,
    },
    store::TestDb,
    tools::mac::{self, ALLOWED, Mac, MacTool, STOPPED},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider, ToolCall,
        ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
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
        approved: approved.map(str::to_owned),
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

#[tokio::test]
async fn a_session_begins_first_ends_last_and_runs_the_turns_actions() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let (mac, registry) = turn(connection, Some("click-1"));

    let looked = run(&registry, "look-1", "mac_look", json!({})).await;
    assert!(looked.is_success(), "{}", looked.output());
    let looked = looked.output();
    assert!(
        looked.contains("Frontmost app: Notes, window \"Shopping\""),
        "{looked}"
    );
    assert!(looked.contains("[0] button \"New Note\""), "{looked}");
    assert!(
        looked.contains("- Notes: \"Shopping\" at (0, 25), 800x600 points"),
        "{looked}"
    );

    // The allowed call only allows: the model looks again first.
    let allowed = run(&registry, "click-1", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(allowed.output(), ALLOWED);
    let clicked = run(&registry, "click-2", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(clicked.output(), "pressed New Note");
    // The OK covers the rest of the turn.
    let typed = run(&registry, "type-1", "mac_type", json!({ "text": "milk" })).await;
    assert_eq!(typed.output(), "Done.");
    let pressed = run(&registry, "key-1", "mac_key", json!({ "keys": "cmd+s" })).await;
    assert!(pressed.is_success());

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(
        sessions,
        vec![vec![
            Request::Begin {
                goal: "add milk to my shopping note".to_owned(),
                holds: true,
                work: None,
            },
            Request::Tree { max_elements: 300 },
            Request::Windows {},
            Request::Click {
                target: Target::Element { index: 0 },
                button: MouseButton::Left,
                count: 1,
            },
            Request::Type {
                text: "milk".to_owned()
            },
            Request::Key {
                press: "cmd+s".parse().expect("a key press")
            },
            Request::End {},
        ]]
    );
}

#[tokio::test]
async fn the_first_action_of_a_turn_asks_once() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let (mac, registry) = turn(connection, None);

    // Reading never asks.
    assert!(
        run(&registry, "look-1", "mac_look", json!({}))
            .await
            .is_success()
    );

    let asked = run(&registry, "click-1", "mac_click", json!({ "element": 0 })).await;
    let payload = asked.payload().expect("the click asks first");
    let approval = &payload
        .as_any()
        .downcast_ref::<crate::apps::permissions::ApprovalPayload>()
        .expect("an approval card")
        .approval;
    assert_eq!(approval.app, "Mac");
    assert_eq!(approval.action, "use your Mac");
    assert_eq!(approval.fields[0].label, "For");
    assert_eq!(approval.fields[0].value, "add milk to my shopping note");
    assert_eq!(approval.fields[1].value, "click element 0");
    // Still asking: nothing was allowed.
    let asked = run(&registry, "type-1", "mac_type", json!({ "text": "milk" })).await;
    assert!(asked.payload().is_some());

    drop(registry);
    drop(mac);
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(sessions.len(), 1);
    assert!(
        !sessions[0]
            .iter()
            .any(|request| matches!(request, Request::Click { .. } | Request::Type { .. }))
    );
}

#[tokio::test]
async fn dropping_a_turn_ends_its_session() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let (sessions, mut ended) = mpsc::unbounded_channel();
    let fake = fake_mac(mac_connection.clone(), move |request| {
        if matches!(request, Request::End {}) {
            let _ = sessions.send(());
        }
        willing(request)
    });
    let (mac, registry) = turn(connection, None);
    assert!(
        run(&registry, "look-1", "mac_look", json!({}))
            .await
            .is_success()
    );

    // A turn cut off ends without calling `end`.
    drop(registry);
    drop(mac);
    within("End", ended.recv()).await.expect("the Mac got End");
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(sessions[0].last(), Some(&Request::End {}));
}

#[tokio::test]
async fn stop_on_the_mac_ends_the_turns_use_of_it() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::Click { .. } => Reply::Stopped {},
        other => willing(other),
    });
    let (mac, registry) = turn(connection, None);
    mac.session.allow();
    assert!(
        run(&registry, "look-1", "mac_look", json!({}))
            .await
            .is_success()
    );

    let clicked = run(&registry, "click-1", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(clicked.output(), STOPPED);
    // No session opens again this turn.
    let looked = run(&registry, "look-2", "mac_look", json!({})).await;
    assert_eq!(looked.output(), STOPPED);

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert!(matches!(sessions[0].last(), Some(Request::Click { .. })));
}

/// A fake Mac that holds each click for the user for `held`, saying so with `Holding` every
/// `every` when given, then does it. The rest it does at once.
fn holding_mac(
    connection: Connection,
    held: Duration,
    every: Option<Duration>,
) -> tokio::task::JoinHandle<Vec<Request>> {
    tokio::spawn(async move {
        let mut requests = Vec::new();
        let Ok((mut send, mut recv)) = connection.accept_bi().await else {
            return requests;
        };

        while let Ok(Some(request)) = read_frame::<Request>(&mut recv).await {
            if matches!(request, Request::Click { .. }) {
                let until = tokio::time::Instant::now() + held;

                while tokio::time::Instant::now() < until {
                    tokio::time::sleep(every.unwrap_or(held)).await;

                    if every.is_some() {
                        let holding = Reply::Holding {
                            held: crate::protocol::desktop::Held::Paused,
                        };
                        let _ = write_frame(&mut send, &holding).await;
                    }
                }
            }

            let ends = matches!(request, Request::End {});
            let reply = willing(&request);
            requests.push(request);

            if write_frame(&mut send, &reply).await.is_err() || ends {
                break;
            }
        }

        let _ = send.finish();
        requests
    })
}

/// A turn's Mac tools where each reply may take `wait`, allowed to act.
fn turn_waiting(connection: Connection, wait: Duration) -> (Arc<Mac>, ToolRegistry) {
    let mac = Arc::new(Mac {
        session: MacSession::new(connection, "add milk to my shopping note".to_owned())
            .with_reply_wait(wait),
        files: None,
        approved: None,
        describer: None,
        free: HashSet::new(),
        told_chrome_setting: Default::default(),
        seen: Default::default(),
        risks_allowed: Default::default(),
    });
    mac.session.allow();
    let mut registry = ToolRegistry::new();
    mac::register(&mut registry, &mac, true);
    (mac, registry)
}

/// Runs `name` with `cancel`, with the progress lines it reported.
async fn run_telling(
    registry: &ToolRegistry,
    name: &str,
    args: Value,
    cancel: &CancellationToken,
) -> (ToolResult, Vec<String>) {
    let call = ToolCall {
        id: format!("{name}-1"),
        name: name.to_owned(),
        arguments: args,
    };
    let (progress, mut lines) = mpsc::unbounded_channel();
    let result = registry
        .execute_with_progress(&call, None, cancel, progress)
        .await;
    let mut told = Vec::new();

    while let Ok(line) = lines.try_recv() {
        told.push(line);
    }

    (result, told)
}

#[tokio::test]
async fn a_click_held_for_the_user_waits_past_the_reply_wait_and_tells_the_turn() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    // Held many times as long as a reply may take, saying so all along.
    let fake = holding_mac(
        mac_connection.clone(),
        Duration::from_millis(1500),
        Some(Duration::from_millis(50)),
    );
    let (mac, registry) = turn_waiting(connection, Duration::from_millis(250));
    // Only the Mac's waits limit an action, never the call as a whole.
    let limit = |name: &str| registry.get(name).expect(name).timeout_secs();
    assert_eq!(limit("mac_click"), None);
    assert_eq!(limit("chrome_type"), None);
    assert_eq!(limit("mac_look"), Some(120));

    let (clicked, told) = within(
        "the held click",
        run_telling(
            &registry,
            "mac_click",
            json!({ "element": 0 }),
            &CancellationToken::new(),
        ),
    )
    .await;
    assert!(clicked.is_success(), "{}", clicked.output());
    assert!(
        !told.is_empty(),
        "the turn heard nothing while the click was held"
    );
    assert!(
        told.iter().all(|line| line.contains("took over")),
        "{told:?}"
    );

    mac.session.end().await;
    let requests = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert!(
        matches!(requests.first(), Some(Request::Begin { holds: true, .. })),
        "{requests:?}"
    );
    assert_eq!(requests.last(), Some(&Request::End {}));
}

#[tokio::test]
async fn a_mac_that_never_says_it_holds_times_out_as_before() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    // An app released before `Holding`: silent while it holds the click.
    let fake = holding_mac(mac_connection.clone(), Duration::from_millis(1500), None);
    let (mac, registry) = turn_waiting(connection, Duration::from_millis(250));

    let (clicked, told) = within(
        "the click",
        run_telling(
            &registry,
            "mac_click",
            json!({ "element": 0 }),
            &CancellationToken::new(),
        ),
    )
    .await;
    assert!(!clicked.is_success());
    assert!(
        clicked.output().contains("did not answer in time"),
        "{}",
        clicked.output()
    );
    assert!(told.is_empty(), "{told:?}");

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let _ = within("the fake Mac", fake).await;
}

#[tokio::test]
async fn stopping_the_turn_while_a_click_is_held_ends_the_session() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = holding_mac(
        mac_connection.clone(),
        Duration::from_millis(1500),
        Some(Duration::from_millis(50)),
    );
    let (mac, registry) = turn_waiting(connection, Duration::from_millis(250));
    let cancel = CancellationToken::new();
    let stopping = {
        let cancel = cancel.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            cancel.cancel();
        }
    };

    let ((clicked, _), ()) = within("the stopped click", async {
        tokio::join!(
            run_telling(&registry, "mac_click", json!({ "element": 0 }), &cancel),
            stopping
        )
    })
    .await;
    assert!(!clicked.is_success());
    assert!(
        clicked.output().contains("cancelled"),
        "{}",
        clicked.output()
    );

    // The dropped request ended the session: the Mac got End.
    drop(registry);
    drop(mac);
    let requests = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(requests.last(), Some(&Request::End {}), "{requests:?}");
}

#[tokio::test]
async fn a_failed_request_says_which_permission_is_missing() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let _fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::Tree { .. } => Reply::Failed {
            reason: "cannot read the window".to_owned(),
            missing: Some(Permission::Accessibility),
        },
        other => willing(other),
    });
    let (_mac, registry) = turn(connection, None);

    let looked = run(&registry, "look-1", "mac_look", json!({})).await;
    assert!(!looked.is_success());
    assert!(looked.output().contains("cannot read the window"));
    assert!(
        looked
            .output()
            .contains("needs the Accessibility permission")
    );
}

#[tokio::test]
async fn bad_arguments_never_reach_the_mac() {
    let (router, mut connections) = server().await;
    let (_mac, _mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let (mac, registry) = turn(connection, None);
    mac.session.allow();

    let pressed = run(&registry, "key-1", "mac_key", json!({ "keys": "hyper+t" })).await;
    assert!(!pressed.is_success());
    assert!(pressed.output().contains("not a modifier"));
    let clicked = run(&registry, "click-1", "mac_click", json!({ "x": 4 })).await;
    assert!(!clicked.is_success());
}

#[tokio::test]
async fn the_registry_keeps_the_newest_link_of_each_key() {
    let (router, mut connections) = server().await;
    let key = SecretKey::generate();
    let (_mac, first_mac) = dial(router.endpoint().addr(), key.clone()).await;
    let first = within("the link", connections.recv())
        .await
        .expect("a link");
    let desktops = Desktops::default();
    desktops.add("alice", first.clone(), Some("Sam's Mac".into()));
    assert_eq!(
        desktops
            .of_user("alice")
            .map(|link| link.connection.stable_id()),
        Some(first.stable_id())
    );
    assert_eq!(
        desktops.of_user("alice").and_then(|link| link.name),
        Some("Sam's Mac".to_owned())
    );
    assert!(desktops.of_user("bob").is_none());

    let (_again, _second_mac) = dial(router.endpoint().addr(), key).await;
    let second = within("the link", connections.recv())
        .await
        .expect("a link");
    desktops.add("alice", second.clone(), None);
    // The older connection is closed, and removing it keeps the newer one.
    assert!(matches!(
        within("the old link to close", first_mac.closed()).await,
        ConnectionError::ApplicationClosed(_)
    ));
    desktops.remove(&first);
    assert_eq!(
        desktops
            .of_user("alice")
            .map(|link| link.connection.stable_id()),
        Some(second.stable_id())
    );

    desktops.remove(&second);
    assert!(desktops.of_user("alice").is_none());
}

#[test]
fn a_goal_is_one_short_line() {
    let conversation = Conversation::new();
    assert_eq!(goal("  open\n Safari ", &conversation), "open Safari");
    let long = "word ".repeat(40);
    let cut = goal(&long, &conversation);
    assert!(cut.chars().count() <= MAX_GOAL_CHARS, "{cut}");
    assert!(cut.ends_with("..."));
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

    async fn user(&self, key: &SecretKey) -> Arc<User> {
        self.app
            .sign_in(&key.public())
            .await
            .expect("signing in")
            .expect("a new key is never revoked")
            .user
    }
}

#[tokio::test]
async fn a_linked_mac_is_usable_until_it_disconnects() {
    let linked = Linked::new().await;
    let key = SecretKey::generate();
    let user = linked.user(&key).await;
    let (_mac, connection) = dial(linked.router.endpoint().addr(), key).await;

    within("the Mac to link", async {
        while linked.app.mac_of(user.id()).is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;

    connection.close(VarInt::from_u32(0), b"quit");
    within("the Mac to unlink", async {
        while linked.app.mac_of(user.id()).is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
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

/// A Mac whose Chrome has one tab, on GitHub's notifications.
fn chrome(request: &Request) -> Reply {
    match request {
        Request::BrowserTabs {} => Reply::Tabs {
            tabs: vec![Tab {
                id: TabId(41),
                title: "Notifications".to_owned(),
                url: "https://github.com/notifications".to_owned(),
                window: 1,
                active: true,
            }],
        },
        Request::BrowserRead { .. } | Request::BrowserFind { .. } => Reply::Page(Page {
            tab: TabId(41),
            title: "Notifications".to_owned(),
            url: "https://github.com/notifications".to_owned(),
            text: "[3] link \"Fix the build\"\n[4] textbox \"Filter\"".to_owned(),
            truncated: true,
        }),
        Request::BrowserOpen { .. } => done("Opened it in tab 42."),
        other => willing(other),
    }
}

#[tokio::test]
async fn chrome_tools_read_and_act_without_asking() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), chrome);
    let (mac, registry) = turn(connection, None);

    let tabs = run(&registry, "tabs-1", "chrome_tabs", json!({})).await;
    assert!(
        tabs.output().contains(
            "- tab 41 (window 1, active): \"Notifications\" https://github.com/notifications"
        ),
        "{}",
        tabs.output()
    );
    let page = run(&registry, "read-1", "chrome_read", json!({ "tab": 41 })).await;
    assert!(page.output().starts_with("Tab 41: \"Notifications\""));
    assert!(page.output().contains("[3] link \"Fix the build\""));
    assert!(page.output().contains("chrome_find"));

    // The user chose that using the Mac never asks: acting in Chrome runs at once.
    let clicked = run(
        &registry,
        "click-1",
        "chrome_click",
        json!({ "element": 3 }),
    )
    .await;
    assert!(clicked.payload().is_none());
    assert_eq!(clicked.output(), "Done.");
    let typed = run(
        &registry,
        "type-1",
        "chrome_type",
        json!({ "element": 4, "text": "ci", "submit": true }),
    )
    .await;
    assert!(typed.is_success());
    let opened = run(
        &registry,
        "open-1",
        "chrome_open",
        json!({ "url": "github.com/pulls" }),
    )
    .await;
    assert_eq!(opened.output(), "Opened it in tab 42.");
    let refused = run(
        &registry,
        "open-2",
        "chrome_open",
        json!({ "url": "file:///etc/hosts" }),
    )
    .await;
    assert!(!refused.is_success());
    assert!(!mac.session.allowed());

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(
        sessions[0][1..sessions[0].len() - 1],
        [
            Request::BrowserTabs {},
            Request::BrowserRead {
                tab: Some(TabId(41)),
                max_chars: 12_000,
            },
            Request::BrowserClick {
                tab: None,
                element: ElementRef(3),
            },
            Request::BrowserType {
                tab: None,
                element: ElementRef(4),
                text: "ci".to_owned(),
                submit: true,
            },
            Request::BrowserOpen {
                url: "https://github.com/pulls".to_owned(),
                tab: None,
            },
        ]
    );
}

#[tokio::test]
async fn chrome_says_how_to_turn_on_its_javascript_setting() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let _fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::BrowserRead { .. } => Reply::Failed {
            reason: "Chrome refused the page script.".to_owned(),
            missing: Some(Permission::ChromeJavaScript),
        },
        other => willing(other),
    });
    let (_mac, registry) = turn(connection, None);

    let read = run(&registry, "read-1", "chrome_read", json!({})).await;
    assert!(!read.is_success());
    assert!(
        read.output()
            .contains("View > Developer > Allow JavaScript from Apple Events"),
        "{}",
        read.output()
    );
    // It still clicks and types on the page meanwhile.
    assert!(read.output().contains("mac_click"), "{}", read.output());
    assert!(read.output().contains("Do not wait"), "{}", read.output());

    // Told once: a second failure does not ask for the setting again.
    let again = run(&registry, "read-2", "chrome_read", json!({})).await;
    assert!(!again.is_success());
    assert!(
        !again.output().contains("View > Developer"),
        "{}",
        again.output()
    );
    assert!(again.output().contains("mac_click"), "{}", again.output());
}

#[tokio::test]
async fn an_action_the_user_lets_run_never_asks() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let (mac, registry) = turn_freeing(connection, None, HashSet::from([MacTool::Click]));

    let clicked = run(&registry, "click-1", "mac_click", json!({ "element": 0 })).await;
    assert_eq!(clicked.output(), "pressed New Note");
    // An action still set to ask asks.
    let typed = run(&registry, "type-1", "mac_type", json!({ "text": "milk" })).await;
    assert!(typed.payload().is_some(), "typing asks first");

    mac.session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
}

#[tokio::test]
async fn a_mac_too_old_for_a_request_reads_as_lost() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    // An older app fails to read the request and drops the stream.
    let old = tokio::spawn(async move {
        let (send, mut recv) = mac_connection.accept_bi().await.expect("a stream");
        let mut bytes = [0; 4];
        let _ = tokio::io::AsyncReadExt::read_exact(&mut recv, &mut bytes).await;
        drop((send, recv));
        mac_connection
    });
    let request = Request::ConnectApp {
        slug: "fastmail".to_owned(),
        add: false,
    };

    let asked = within("the answer", ask_once(&connection, &request, WAIT)).await;
    assert!(matches!(asked, Err(MacError::Lost(_))), "{asked:?}");
    drop(old);
}

#[tokio::test]
async fn a_mac_in_live_mode_pushes_its_screen_until_it_finishes_the_stream() {
    let linked = Linked::new().await;
    let key = SecretKey::generate();
    let user = linked.user(&key).await;
    let (_mac, connection) = dial(linked.router.endpoint().addr(), key).await;
    let screens = within("the Mac to link", async {
        loop {
            if let Some(screens) = linked.app.screens_of(user.id()) {
                return screens;
            }

            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(screens.newest().is_none());

    let mut send = connection.open_uni().await.expect("a push stream");
    let update = |seq: u64, window: &str| {
        Push::Screen(crate::protocol::desktop::ScreenUpdate {
            seq,
            tree: Tree {
                app: "Notes".into(),
                window: Some(window.into()),
                text: String::new(),
                elements: 0,
                truncated: false,
                table: Some(TableId(seq)),
            },
            focused: None,
            url: None,
            loading: false,
            noticed: Vec::new(),
            frame: None,
            held: None,
        })
    };

    for (seq, window) in [(1, "One"), (2, "Two")] {
        write_frame(&mut send, &update(seq, window))
            .await
            .expect("a push");
    }

    within("the newest push", async {
        while screens.newest().map(|seen| seen.update.seq) != Some(2) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert_eq!(
        screens.newest().unwrap().update.tree.window.as_deref(),
        Some("Two")
    );

    // Live mode ended: what it pushed is dropped.
    send.finish().expect("the stream finishes");
    within("the pushes to be dropped", async {
        while screens.newest().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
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

#[tokio::test]
async fn the_planner_s_choice_of_where_to_work_goes_out_with_begin() {
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), willing);
    let session = MacSession::new(connection, "add milk to my shopping note".to_owned());

    // Before the session opens, the choice waits for its Begin.
    session.set_work(Work::Background).await.expect("noted");
    session.ask(&Request::Windows {}).await.expect("an answer");
    // Once open, a change goes out at once; the same choice again sends nothing.
    session.set_work(Work::Foreground).await.expect("sent");
    session
        .set_work(Work::Foreground)
        .await
        .expect("nothing to send");

    session.end().await;
    mac_connection.close(VarInt::from_u32(0), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    let begin = |work| Request::Begin {
        goal: "add milk to my shopping note".to_owned(),
        holds: true,
        work: Some(work),
    };
    assert_eq!(
        sessions,
        vec![vec![
            begin(Work::Background),
            Request::Windows {},
            begin(Work::Foreground),
            Request::End {},
        ]]
    );
}

/// The turn's devices with the Mac on `connection`, named and allowed to act.
fn devices_with(connection: Connection, workspace: &std::path::Path) -> Arc<crate::tools::Devices> {
    use crate::tools::{Devices, MacAccess, ServerAccess};

    Arc::new(Devices {
        server: ServerAccess::Runs,
        workspace: workspace.to_owned(),
        mac_name: Some("Sam's MacBook Air".to_owned()),
        mac: MacAccess::Full(connection),
    })
}

async fn call_tool(tool: &dyn Tool, id: &str, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    within(
        "the call",
        tool.execute(ToolContext::new(id, args, None, &cancel)),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn send_file_sends_a_file_the_mac_reads() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::ReadFile { path } if path.as_os_str() == "~/Desktop/report.pdf" => {
            Reply::File(MacFile {
                name: "report.pdf".into(),
                data: b"%PDF-1.7".to_vec(),
            })
        }
        Request::ReadFile { path } if path.as_os_str() == "~/notes.txt" => Reply::File(MacFile {
            name: "notes.txt".into(),
            data: b"milk, eggs".to_vec(),
        }),
        _ => Reply::Failed {
            reason: "No such file on the Mac.".into(),
            missing: None,
        },
    });
    let workspace = tempfile::tempdir().unwrap();
    let devices = devices_with(connection, workspace.path());
    let send = crate::tools::SendFileTool::new(
        user.clone(),
        uuid::Uuid::new_v4(),
        devices.clone(),
        None,
        false,
    );
    let read = crate::tools::ReadFileTool::new(user.clone(), uuid::Uuid::new_v4(), devices);

    let sent = call_tool(
        &send,
        "send",
        json!({ "source": { "path": "~/Desktop/report.pdf", "device": "Sam's MacBook Air" } }),
    )
    .await;
    assert!(sent.is_success(), "{}", sent.output());
    let sent: Value = serde_json::from_str(&sent.output()).unwrap();
    assert_eq!(sent["action"], "send_file");
    assert_eq!(sent["file"]["name"], "report.pdf");
    assert_eq!(sent["file"]["mime"], "application/pdf");
    let id = sent["file"]["id"].as_str().unwrap();
    let part = user
        .file_part(id, 0, 1024)
        .await
        .unwrap()
        .expect("its bytes");
    assert_eq!(part.data, b"%PDF-1.7");

    let text = call_tool(
        &read,
        "read",
        json!({ "path": "~/notes.txt", "device": "mac" }),
    )
    .await;
    assert_eq!(text.output(), "milk, eggs");

    let missing = call_tool(
        &send,
        "send",
        json!({ "source": { "path": "~/gone.txt", "device": "mac" } }),
    )
    .await;
    assert!(!missing.is_success());
    assert!(
        missing.output().contains("No such file"),
        "{}",
        missing.output()
    );

    mac_connection.close(0u32.into(), b"done");
    let _ = fake.await;
}

#[tokio::test]
async fn send_file_to_the_mac_asks_then_sends_the_bytes_of_each_source() {
    use crate::protocol::desktop::{FileBytes, SavedFile};
    use base64::{Engine, engine::general_purpose::STANDARD};

    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let chat = uuid::Uuid::new_v4();
    let kept = user
        .save_file(chat, "statement.pdf", "application/pdf", b"%PDF-kept")
        .await
        .unwrap();
    let mut on_server = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut on_server, b"from the server").unwrap();
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::SaveFile { path, data, .. } => Reply::Saved(SavedFile {
            path: path.to_string_lossy().replace('~', "/Users/someone").into(),
            size: data.0.len() as u64,
        }),
        _ => Reply::Failed {
            reason: "unexpected".into(),
            missing: None,
        },
    });
    let workspace = tempfile::tempdir().unwrap();
    let devices = devices_with(connection, workspace.path());
    let tool = |approved: Option<&str>| {
        crate::tools::SendFileTool::new(
            user.clone(),
            chat,
            devices.clone(),
            approved.map(str::to_owned),
            false,
        )
    };

    let asked = call_tool(
        &tool(None),
        "save",
        json!({ "source": { "file_id": kept }, "to": { "device": "mac", "path": "~/Documents/a.pdf" } }),
    )
    .await;
    assert!(asked.is_interrupt(), "{}", asked.output());

    let sources = [
        (json!({ "file_id": kept }), b"%PDF-kept".to_vec()),
        (
            json!({ "data_base64": STANDARD.encode("base64 bytes") }),
            b"base64 bytes".to_vec(),
        ),
        (
            json!({ "path": on_server.path() }),
            b"from the server".to_vec(),
        ),
    ];
    let mut expected = Vec::new();

    for (n, (source, data)) in sources.into_iter().enumerate() {
        let path = format!("~/Documents/HSBC/{n}.pdf");
        let args = json!({
            "source": source,
            "to": { "device": "mac", "path": path, "overwrite": n == 2 }
        });

        let saved = call_tool(&tool(Some("save")), "save", args).await;
        assert!(saved.is_success(), "{}", saved.output());
        assert!(
            saved
                .output()
                .contains(&format!("/Users/someone/Documents/HSBC/{n}.pdf")),
            "{}",
            saved.output()
        );
        expected.push(Request::SaveFile {
            path: path.into(),
            data: FileBytes(data),
            overwrite: n == 2,
        });
    }

    let missing = call_tool(
        &tool(Some("save")),
        "save",
        json!({ "source": { "file_id": "gone" }, "to": { "device": "mac", "path": "~/a.pdf" } }),
    )
    .await;
    assert!(!missing.is_success());
    assert!(
        missing.output().contains("No file gone"),
        "{}",
        missing.output()
    );

    mac_connection.close(0u32.into(), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    assert_eq!(sessions.concat(), expected);
}

/// "Allow in this chat" on one save lets the chat's next save run without a card, while
/// another chat still asks; "Always allow" frees saves in every chat.
#[tokio::test]
async fn a_mac_save_allowed_in_a_chat_stops_asking_there_only() {
    use crate::{apps::permissions, protocol::desktop::SavedFile};

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let (chat, other) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let key = crate::account::user::UserKey::for_test("alice");
    for (n, id) in [chat, other].into_iter().enumerate() {
        crate::store::test_turn(&store, &key, id, "Save the court papers", n as i64 + 1)
            .await
            .unwrap();
    }
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::SaveFile { path, data, .. } => Reply::Saved(SavedFile {
            path: path.clone(),
            size: data.0.len() as u64,
        }),
        _ => Reply::Failed {
            reason: "unexpected".into(),
            missing: None,
        },
    });
    let workspace = tempfile::tempdir().unwrap();
    let devices = devices_with(connection, workspace.path());
    let saves_free = |chat: uuid::Uuid| {
        let user = user.clone();
        async move {
            let mut rules = user.app_rules().await.unwrap();
            rules.allow_in_chat(user.chat_allows(chat).await.unwrap());
            permissions::mac_saves_free(&rules)
        }
    };
    let save = |chat: uuid::Uuid, free: bool, n: u32| {
        let tool = crate::tools::SendFileTool::new(user.clone(), chat, devices.clone(), None, free);
        let args = json!({
            "source": { "data_base64": "UERG" },
            "to": { "device": "mac", "path": format!("~/Documents/Legal/{n}.pdf") }
        });
        async move { call_tool(&tool, "save", args).await }
    };

    let first = save(chat, saves_free(chat).await, 1).await;
    assert!(first.is_interrupt(), "{}", first.output());

    permissions::allow_in_chat(&user, chat, crate::tools::file::NAME, false)
        .await
        .unwrap();

    let next = save(chat, saves_free(chat).await, 2).await;
    assert!(next.is_success(), "{}", next.output());
    let elsewhere = save(other, saves_free(other).await, 3).await;
    assert!(elsewhere.is_interrupt(), "{}", elsewhere.output());

    permissions::allow_always_in(&user, crate::tools::file::NAME, false)
        .await
        .unwrap();

    let always = save(other, saves_free(other).await, 4).await;
    assert!(always.is_success(), "{}", always.output());

    mac_connection.close(0u32.into(), b"done");
    let _ = fake.await;
}

#[tokio::test]
async fn send_file_copies_a_file_from_the_mac_onto_the_server() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::ReadFile { path } if path.as_os_str() == "~/Downloads/card.pdf" => {
            Reply::File(MacFile {
                name: "card.pdf".into(),
                data: b"%PDF-card".to_vec(),
            })
        }
        _ => Reply::Failed {
            reason: "No such file on the Mac.".into(),
            missing: None,
        },
    });
    let workspace = tempfile::tempdir().unwrap();
    let tool = crate::tools::SendFileTool::new(
        user,
        uuid::Uuid::new_v4(),
        devices_with(connection, workspace.path()),
        None,
        false,
    );
    let args = json!({
        "source": { "path": "~/Downloads/card.pdf", "device": "mac" },
        "to": { "path": "hsbc/" }
    });

    let saved = call_tool(&tool, "pull", args).await;
    assert!(saved.is_success(), "{}", saved.output());
    assert_eq!(
        std::fs::read(workspace.path().join("hsbc/card.pdf")).unwrap(),
        b"%PDF-card"
    );

    mac_connection.close(0u32.into(), b"done");
    let _ = fake.await;
}

#[tokio::test]
async fn run_command_runs_on_the_mac_it_names_and_asks_before_a_brew_install() {
    use crate::protocol::desktop::CommandRun;

    let (router, mut connections) = server().await;
    let (_mac, mac_connection) = dial(router.endpoint().addr(), SecretKey::generate()).await;
    let connection = within("the link", connections.recv())
        .await
        .expect("a link");
    let fake = fake_mac(mac_connection.clone(), |request| match request {
        Request::RunCommand { command, .. } => Reply::Ran(CommandRun {
            exit_code: Some(0),
            stdout: format!("ran {command}"),
            stderr: String::new(),
            timed_out: false,
        }),
        _ => Reply::Failed {
            reason: "unexpected".into(),
            missing: None,
        },
    });
    let workspace = tempfile::tempdir().unwrap();
    let devices = devices_with(connection, workspace.path());
    let tool = |approved: Option<&str>| {
        crate::tools::RunCommandTool::new(devices.clone(), approved.map(str::to_owned), None)
    };

    let ran = call_tool(
        &tool(None),
        "run",
        json!({ "command": "sw_vers", "device": "mac" }),
    )
    .await;
    assert!(ran.is_success(), "{}", ran.output());
    assert!(ran.output().contains("ran sw_vers"), "{}", ran.output());

    let install = json!({ "command": "brew install ripgrep", "device": "Sam's MacBook Air" });
    let asked = call_tool(&tool(None), "brew", install.clone()).await;
    assert!(asked.is_interrupt(), "{}", asked.output());

    let installed = call_tool(&tool(Some("brew")), "brew", install).await;
    assert!(installed.is_success(), "{}", installed.output());

    let blocked = call_tool(
        &tool(None),
        "run",
        json!({ "command": "security find-generic-password -s x -w", "device": "mac" }),
    )
    .await;
    assert!(
        !blocked.is_success() && !blocked.is_interrupt(),
        "{}",
        blocked.output()
    );

    mac_connection.close(0u32.into(), b"done");
    let sessions = within("the fake Mac", fake)
        .await
        .expect("the fake Mac ran");
    let commands: Vec<&str> = sessions
        .iter()
        .flatten()
        .filter_map(|request| match request {
            Request::RunCommand { command, .. } => Some(command.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(commands, ["sw_vers", "brew install ripgrep"]);
}
