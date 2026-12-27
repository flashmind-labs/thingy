//! Sessions against a fake server: two iroh endpoints on this machine, the
//! server opening streams on the app's desktop link as the real one does.

use super::{
    hands::{Handled, Hands, Spot},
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
    Access, DESKTOP_ALPN, Held, Permission, Reply, Request, Target, read_frame, write_frame,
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
