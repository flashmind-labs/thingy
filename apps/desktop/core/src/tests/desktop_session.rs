//! Sessions against a fake server: two iroh endpoints on this machine, the
//! server opening streams on the app's desktop link as the real one does.

use super::{
    hands::{Elsewhere, Handled, Hands, Spot},
    session::{self, Connector, Desktop, Overlay, Place, SessionId},
};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};
use thingy_proto::desktop::{
    Access, DESKTOP_ALPN, Held, MouseButton, Permission, Permissions, Reply, Request, Target,
    read_frame, write_frame,
};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Begin(SessionId, String),
    Point(Spot),
    End(SessionId),
    Missing(Permission),
    Stopped,
    Held(Option<Held>),
}

/// What the overlay was shown. Where the work is goes apart from the rest.
#[derive(Default)]
struct Recorded(Mutex<Vec<Seen>>, Mutex<Vec<Place>>);

impl Recorded {
    fn seen(&self) -> Vec<Seen> {
        self.0.lock().unwrap().clone()
    }

    fn push(&self, seen: Seen) {
        self.0.lock().unwrap().push(seen);
    }
}

impl Overlay for Recorded {
    fn begin(&self, id: SessionId, goal: &str) {
        self.push(Seen::Begin(id, goal.to_owned()));
    }

    fn point(&self, at: Spot) {
        self.push(Seen::Point(at));
    }

    fn end(&self, id: SessionId) {
        self.push(Seen::End(id));
    }

    fn missing(&self, permission: Permission) {
        self.push(Seen::Missing(permission));
    }

    fn stopped(&self) {
        self.push(Seen::Stopped);
    }

    fn held(&self, held: Option<Held>) {
        self.push(Seen::Held(held));
    }

    fn working(&self, place: Place) {
        self.1.lock().unwrap().push(place);
    }
}

/// Hands that click wherever they are told to.
struct Clicker;

impl Hands for Clicker {
    fn handle(&mut self, request: Request) -> Handled {
        match request {
            Request::Click {
                target: Target::Point { x, y },
                ..
            } => Handled {
                reply: Reply::Done {
                    detail: "Clicked.".into(),
                },
                at: Some(Spot { x, y }),
            },
            Request::Key { .. } => Reply::Failed {
                reason: "Accessibility is off.".into(),
                missing: Some(Permission::Accessibility),
            }
            .into(),
            _ => Reply::Done {
                detail: "Done.".into(),
            }
            .into(),
        }
    }
}

async fn local(key: u8, alpns: Vec<Vec<u8>>) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&[key; 32]))
        .alpns(alpns)
        .clear_ip_transports()
        .bind_addr((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .bind()
        .await
        .unwrap()
}

/// The server's side of a desktop link the app serves with `desktop`.
struct Link {
    server: Connection,
    serving: JoinHandle<String>,
    _endpoints: (Endpoint, Endpoint),
}

impl Link {
    async fn open(desktop: Arc<Desktop>) -> Self {
        let server = local(1, vec![DESKTOP_ALPN.to_vec()]).await;
        let app = local(2, Vec::new()).await;
        let (dialed, accepted) = tokio::join!(app.connect(server.addr(), DESKTOP_ALPN), async {
            server.accept().await.unwrap().await.unwrap()
        });
        let dialed = dialed.unwrap();
        let serving = tokio::spawn(async move { session::serve(&dialed, desktop).await });
        Self {
            server: accepted,
            serving,
            _endpoints: (server, app),
        }
    }

    async fn session(&self) -> Session {
        let (send, recv) = self.server.open_bi().await.unwrap();
        Session { send, recv }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

struct Session {
    send: SendStream,
    recv: RecvStream,
}

impl Session {
    async fn ask(&mut self, request: Request) -> Reply {
        write_frame(&mut self.send, &request).await.unwrap();
        read_frame(&mut self.recv).await.unwrap().expect("a reply")
    }

    /// Finishes the stream and waits for the app to finish its side.
    async fn finish(mut self) {
        self.send.finish().unwrap();
        assert_eq!(read_frame::<Reply>(&mut self.recv).await.unwrap(), None);
    }
}

/// Signs in to Fastmail and nothing else.
fn fastmail_only() -> Connector {
    Box::new(|slug, add| {
        Box::pin(async move {
            match (slug.as_str(), add) {
                ("fastmail", false) => Ok(()),
                _ => Err(format!("no sign-in for {slug}")),
            }
        })
    })
}

fn clicker(overlay: Arc<Recorded>) -> Arc<Desktop> {
    Desktop::with_hands(overlay, fastmail_only(), || Box::new(Clicker))
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_app_signs_in_without_the_overlay() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;

    let mut session = link.session().await;
    let connected = session
        .ask(Request::ConnectApp {
            slug: "fastmail".into(),
            add: false,
        })
        .await;
    assert!(matches!(connected, Reply::Done { .. }), "{connected:?}");
    session.finish().await;

    let mut session = link.session().await;
    let refused = session
        .ask(Request::ConnectApp {
            slug: "fastmail".into(),
            add: true,
        })
        .await;
    assert_eq!(
        refused,
        Reply::Failed {
            reason: "no sign-in for fastmail".into(),
            missing: None,
        }
    );
    session.finish().await;

    // Only the ends of streams that never began.
    assert!(
        overlay
            .seen()
            .iter()
            .all(|seen| matches!(seen, Seen::End(_))),
        "{:?}",
        overlay.seen()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn begin_shows_a_click_points_and_end_hides() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let mut session = link.session().await;

    let begun = session
        .ask(Request::Begin {
            goal: "Book a table".into(),
            holds: false,
            work: None,
        })
        .await;
    assert!(matches!(begun, Reply::Done { .. }), "{begun:?}");
    let clicked = session
        .ask(Request::Click {
            target: Target::Point { x: 40.0, y: 60.0 },
            button: MouseButton::Left,
            count: 1,
        })
        .await;
    assert_eq!(
        clicked,
        Reply::Done {
            detail: "Clicked.".into()
        }
    );
    assert!(matches!(
        session.ask(Request::End {}).await,
        Reply::Done { .. }
    ));

    let seen = overlay.seen();
    let Seen::Begin(id, goal) = &seen[0] else {
        panic!("began first: {seen:?}");
    };
    assert_eq!(goal, "Book a table");
    // On this machine the permission check finds nothing granted.
    let at = seen
        .iter()
        .position(|s| *s == Seen::Point(Spot { x: 40.0, y: 60.0 }))
        .expect("the click pointed");
    assert_eq!(seen[at + 1], Seen::End(*id));

    session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_ends_without_end_hides_the_overlay() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "Tidy the desktop".into(),
            holds: false,
            work: None,
        })
        .await;

    session.finish().await;

    let seen = overlay.seen();
    let Seen::Begin(id, _) = seen[0] else {
        panic!("began first: {seen:?}");
    };
    assert_eq!(seen.last(), Some(&Seen::End(id)));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_answers_the_next_request_and_ends_the_stream() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "Send the report".into(),
            holds: false,
            work: None,
        })
        .await;

    desktop.stop();

    assert_eq!(
        session.ask(Request::Tree { max_elements: 50 }).await,
        Reply::Stopped {}
    );
    // The app finished the stream after Stopped.
    assert_eq!(read_frame::<Reply>(&mut session.recv).await.unwrap(), None);
    let seen = overlay.seen();
    assert!(seen.contains(&Seen::Stopped), "{seen:?}");
    assert!(matches!(seen.last(), Some(Seen::End(_))), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_before_a_task_begins_is_not_for_it() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = link.session().await;
    session.ask(Request::Windows {}).await;

    desktop.stop();

    assert!(matches!(
        session
            .ask(Request::Begin {
                goal: "Next task".into(),
                holds: false,
                work: None,
            })
            .await,
        Reply::Done { .. }
    ));
    assert!(matches!(
        session.ask(Request::Windows {}).await,
        Reply::Done { .. }
    ));
    session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_permission_is_asked_for() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let mut session = link.session().await;
    let pressed = session
        .ask(Request::Key {
            press: "cmd+s".parse().unwrap(),
        })
        .await;
    assert!(matches!(
        pressed,
        Reply::Failed {
            missing: Some(Permission::Accessibility),
            ..
        }
    ));
    assert!(
        overlay
            .seen()
            .contains(&Seen::Missing(Permission::Accessibility))
    );
    session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_that_close_more_than_a_tab_need_the_users_words() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let key = |press: &str| Request::Key {
        press: press.parse().unwrap(),
    };
    let refused = |reply: &Reply| matches!(reply, Reply::Failed { reason, missing: None } if reason.starts_with("Refused"));

    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "Close it. Okay.".into(),
            holds: false,
            work: None,
        })
        .await;

    for press in ["cmd+q", "cmd+shift+w", "cmd+option+w", "cmd+shift+q"] {
        let reply = session.ask(key(press)).await;
        assert!(refused(&reply), "{press}: {reply:?}");
    }

    // Inside an Act too.
    let acted = session
        .ask(Request::Act {
            action: Box::new(key("cmd+q")),
            settle_ms: 100,
            max_elements: 10,
        })
        .await;
    assert!(refused(&acted), "{acted:?}");
    // One tab goes on to the hands, which here lack Accessibility.
    let one = session.ask(key("cmd+w")).await;
    assert!(
        matches!(
            one,
            Reply::Failed {
                missing: Some(_),
                ..
            }
        ),
        "{one:?}"
    );
    session.finish().await;

    // Without Begin there are no words at all.
    let mut session = link.session().await;
    assert!(refused(&session.ask(key("cmd+q")).await));
    session.finish().await;

    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "Quit Chrome".into(),
            holds: false,
            work: None,
        })
        .await;
    let quit = session.ask(key("cmd+q")).await;
    assert!(
        matches!(
            quit,
            Reply::Failed {
                missing: Some(_),
                ..
            }
        ),
        "{quit:?}"
    );
    session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_outside_what_the_user_allows_is_refused() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    desktop.set_access(Access {
        commands: true,
        screen: false,
    });
    let link = Link::open(desktop.clone()).await;

    let mut session = link.session().await;
    let begun = session
        .ask(Request::Begin {
            goal: "take over".into(),
            holds: false,
            work: None,
        })
        .await;
    assert!(
        matches!(&begun, Reply::Failed { reason, .. } if reason.contains("See and control the screen")),
        "{begun:?}"
    );
    let read = session.ask(Request::BrowserTabs {}).await;
    assert!(matches!(read, Reply::Failed { .. }), "{read:?}");
    session.finish().await;
    assert!(
        !overlay
            .seen()
            .iter()
            .any(|seen| matches!(seen, Seen::Begin(..))),
        "{:?}",
        overlay.seen()
    );

    desktop.set_access(Access {
        commands: false,
        screen: true,
    });
    let mut session = link.session().await;
    let ran = session
        .ask(Request::ReadFile {
            path: "~/notes.txt".into(),
        })
        .await;
    assert!(
        matches!(&ran, Reply::Failed { reason, .. } if reason.contains("Run commands and use files")),
        "{ran:?}"
    );
    let connected = session
        .ask(Request::ConnectApp {
            slug: "fastmail".into(),
            add: false,
        })
        .await;
    assert!(matches!(connected, Reply::Done { .. }), "{connected:?}");
    session.finish().await;
}

#[test]
fn live_mode_pushes_the_screen_only_while_the_screen_is_allowed() {
    let desktop = clicker(Arc::new(Recorded::default()));
    let live = desktop.live();
    desktop.set_access(Access {
        commands: true,
        screen: false,
    });

    desktop.set_live(true);
    assert!(!*live.borrow());

    desktop.set_access(Access::ALL);
    assert!(*live.borrow());

    desktop.set_access(Access {
        commands: true,
        screen: false,
    });
    assert!(!*live.borrow());
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_run_side_by_side() {
    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let mut one = link.session().await;
    let mut two = link.session().await;
    one.ask(Request::Begin {
        goal: "One".into(),
        holds: false,
        work: None,
    })
    .await;
    two.ask(Request::Begin {
        goal: "Two".into(),
        holds: false,
        work: None,
    })
    .await;
    one.ask(Request::End {}).await;
    assert!(matches!(
        two.ask(Request::Windows {}).await,
        Reply::Done { .. }
    ));
    one.finish().await;
    two.finish().await;
}

#[test]
fn a_computer_that_is_not_a_mac_says_so() {
    let mut hands = Elsewhere;
    assert_eq!(
        hands.handle(Request::Permissions {}).reply,
        Reply::Permissions(Permissions::default())
    );
    assert!(matches!(
        hands
            .handle(Request::Click {
                target: Target::Element { index: 1 },
                button: MouseButton::Left,
                count: 1,
            })
            .reply,
        Reply::Failed { missing: None, .. }
    ));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn startup_asks_for_what_is_missing_once_a_launch() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    // Off a Mac nothing is granted, so both are missing.
    desktop.ask_access();
    desktop.ask_access();
    assert_eq!(
        overlay.seen(),
        vec![
            Seen::Missing(Permission::Accessibility),
            Seen::Missing(Permission::ScreenRecording),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_task_reads_but_acts_only_once_told_to_go_on() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "open mail".into(),
            holds: false,
            work: None,
        })
        .await;

    desktop.pause();
    // Pausing twice is one pause.
    desktop.pause();
    assert_eq!(*desktop.held().borrow(), Some(Held::Paused));

    // Reading goes on.
    let read = session.ask(Request::Tree { max_elements: 10 }).await;
    assert!(matches!(read, Reply::Done { .. }), "{read:?}");

    // An action waits.
    let click = Request::Click {
        target: Target::Point { x: 1.0, y: 2.0 },
        button: MouseButton::Left,
        count: 1,
    };
    write_frame(&mut session.send, &click).await.unwrap();
    let waiting = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        read_frame::<Reply>(&mut session.recv),
    )
    .await;
    assert!(waiting.is_err(), "the click ran while paused");

    assert!(desktop.go_on());
    assert!(!desktop.go_on());
    let reply = read_frame::<Reply>(&mut session.recv).await.unwrap();
    assert!(matches!(reply, Some(Reply::Done { .. })), "{reply:?}");
    assert_eq!(
        overlay
            .seen()
            .into_iter()
            .filter(|seen| matches!(seen, Seen::Held(_)))
            .collect::<Vec<_>>(),
        vec![Seen::Held(Some(Held::Paused)), Seen::Held(None)]
    );
    session.finish().await;
}

#[test]
fn typing_go_on_in_the_chat_lets_a_paused_task_go_on() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay);

    // Nothing is paused: the words go to the chat.
    assert!(!desktop.go_on_if_said("go on"));

    desktop.pause();
    // Another request is not a go on.
    assert!(!desktop.go_on_if_said("open my mail"));
    assert_eq!(*desktop.held().borrow(), Some(Held::Paused));
    assert!(desktop.go_on_if_said("OK, continue please"));
    assert_eq!(*desktop.held().borrow(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_ends_a_paused_task() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "open mail".into(),
            holds: false,
            work: None,
        })
        .await;
    desktop.pause();

    let key = Request::Type { text: "hi".into() };
    write_frame(&mut session.send, &key).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    desktop.stop();

    let reply = read_frame::<Reply>(&mut session.recv).await.unwrap();
    assert_eq!(reply, Some(Reply::Stopped {}));
    assert_eq!(*desktop.held().borrow(), None);
}

fn clicker_holding(overlay: Arc<Recorded>) -> Arc<Desktop> {
    Desktop::holding_every(
        overlay,
        fastmail_only(),
        || Box::new(Clicker),
        std::time::Duration::from_millis(50),
    )
}

fn click() -> Request {
    Request::Click {
        target: Target::Point { x: 1.0, y: 2.0 },
        button: MouseButton::Left,
        count: 1,
    }
}

/// Begins a session for a server that reads `Holding`, pauses, and sends a click.
async fn paused_click(desktop: &Desktop, link: &Link) -> Session {
    let mut session = link.session().await;
    session
        .ask(Request::Begin {
            goal: "open mail".into(),
            holds: true,
            work: None,
        })
        .await;
    desktop.pause();
    write_frame(&mut session.send, &click()).await.unwrap();
    session
}

fn pointed(overlay: &Recorded) -> bool {
    overlay
        .seen()
        .iter()
        .any(|seen| matches!(seen, Seen::Point(_)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_action_says_so_for_as_long_as_it_waits_then_runs() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker_holding(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = paused_click(&desktop, &link).await;

    for _ in 0..3 {
        let reply = read_frame::<Reply>(&mut session.recv).await.unwrap();
        assert_eq!(reply, Some(Reply::Holding { held: Held::Paused }));
    }
    assert!(!pointed(&overlay), "the click ran while paused");

    assert!(desktop.go_on());
    let reply = loop {
        match read_frame::<Reply>(&mut session.recv).await.unwrap() {
            Some(Reply::Holding { .. }) => continue,
            other => break other,
        }
    };
    assert!(matches!(reply, Some(Reply::Done { .. })), "{reply:?}");
    assert!(pointed(&overlay));
    session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_while_an_action_is_held_drops_the_action() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker_holding(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = paused_click(&desktop, &link).await;
    let first = read_frame::<Reply>(&mut session.recv).await.unwrap();
    assert!(matches!(first, Some(Reply::Holding { .. })), "{first:?}");

    // The server's turn was stopped: it ends the session without waiting.
    write_frame(&mut session.send, &Request::End {})
        .await
        .unwrap();
    let dropped = loop {
        match read_frame::<Reply>(&mut session.recv).await.unwrap() {
            Some(Reply::Holding { .. }) => continue,
            other => break other,
        }
    };
    assert!(matches!(dropped, Some(Reply::Failed { .. })), "{dropped:?}");
    let ended = read_frame::<Reply>(&mut session.recv).await.unwrap();
    assert!(matches!(ended, Some(Reply::Done { .. })), "{ended:?}");

    // Going on later runs nothing.
    assert!(desktop.go_on());
    session.finish().await;
    assert!(!pointed(&overlay), "the dropped click ran");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_ends_while_an_action_is_held_ends_the_session() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker_holding(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = paused_click(&desktop, &link).await;
    let first = read_frame::<Reply>(&mut session.recv).await.unwrap();
    assert!(matches!(first, Some(Reply::Holding { .. })), "{first:?}");

    session.send.finish().unwrap();
    while let Some(reply) = read_frame::<Reply>(&mut session.recv).await.unwrap() {
        assert!(matches!(reply, Reply::Holding { .. }), "{reply:?}");
    }

    assert!(desktop.go_on());
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!pointed(&overlay), "the click ran after the session ended");
    assert!(
        overlay
            .seen()
            .iter()
            .any(|seen| matches!(seen, Seen::End(_)))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_begin_does_not_undo_a_stop() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay.clone());
    let link = Link::open(desktop.clone()).await;
    let mut session = link.session().await;
    let begin = |work| Request::Begin {
        goal: "Book a table".into(),
        holds: false,
        work,
    };

    let begun = session.ask(begin(None)).await;
    assert!(matches!(begun, Reply::Done { .. }), "{begun:?}");
    desktop.stop();
    // The planner changes where it works: the task stays stopped.
    let again = session
        .ask(begin(Some(thingy_proto::desktop::Work::Background)))
        .await;
    assert_eq!(again, Reply::Stopped {});
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stdio_mcp_server_runs_on_a_stream_of_its_own() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let overlay = Arc::new(Recorded::default());
    let link = Link::open(clicker(overlay.clone())).await;
    let Session { mut send, recv } = link.session().await;
    let mut recv = BufReader::new(recv);
    let start = Request::McpStdio {
        command: "sh".into(),
        args: vec!["-c".into(), super::mcp::tests::FAKE_SERVER.into()],
        env: super::mcp::tests::fake_env(),
    };
    write_frame(&mut send, &start).await.unwrap();
    let started: Reply = read_frame(&mut recv).await.unwrap().unwrap();
    assert!(matches!(started, Reply::Done { .. }), "{started:?}");

    send.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{}}\n")
        .await
        .unwrap();
    let line = recv.lines().next_line().await.unwrap().unwrap();
    assert!(
        line.contains("\"id\":7") && line.contains("hello from the Mac"),
        "{line}"
    );

    send.finish().unwrap();
    // It shows no overlay.
    assert!(overlay.seen().is_empty(), "{:?}", overlay.seen());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stdio_mcp_server_needs_the_commands_group() {
    let overlay = Arc::new(Recorded::default());
    let desktop = clicker(overlay);
    desktop.set_access(thingy_proto::desktop::Access {
        commands: false,
        screen: true,
    });
    let link = Link::open(desktop).await;
    let mut session = link.session().await;

    let refused = session
        .ask(Request::McpStdio {
            command: "sh".into(),
            args: vec![],
            env: Default::default(),
        })
        .await;
    let Reply::Failed { reason, .. } = refused else {
        panic!("{refused:?}");
    };
    assert!(reason.contains("Run commands"), "{reason}");
}
