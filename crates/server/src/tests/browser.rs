use super::*;
use crate::{
    agent::models::ModelChoices,
    api::http,
    app::{App, ServerTools, testing::NoModel},
    protocol::{
        BrowserEvent, BrowserField, BrowserInput, BrowserPageAct, GetBrowserField, UseBrowserPage,
        WatchBrowser, client::Client,
    },
    push::Pulse,
    store::TestDb,
};
use flashmind::types::AgentLlmConfig;
use futures::{SinkExt, StreamExt};
use iroh::SecretKey;
use std::{
    os::unix::fs::PermissionsExt,
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

/// Stands in for `agent-browser batch`: it logs each command, and Chrome runs
/// from an `open` to a `close`.
const FAKE: &str = include_str!("../../tests/fixtures/agent-browser");

/// Serves viewers: an agent's command that typed a secret, then a frame.
/// Passes on what a viewer sends.
async fn pictures(listener: TcpListener, got: mpsc::UnboundedSender<Value>) {
    loop {
        let (socket, _) = listener.accept().await.expect("a viewer");
        tokio::spawn(show(socket, got.clone()));
    }
}

async fn show(socket: TcpStream, got: mpsc::UnboundedSender<Value>) {
    let mut stream = tokio_tungstenite::accept_async(socket)
        .await
        .expect("a websocket");
    let said = [
        json!({ "type": "tabs", "tabs": [{ "active": true, "url": "https://example.com/login" }] }),
        json!({ "type": "command", "action": "fill", "params": { "value": "typed-secret" } }),
        json!({ "type": "frame", "seq": 7, "data": "/9j/", "metadata": { "deviceWidth": 800, "deviceHeight": 600 } }),
    ];

    for message in said {
        stream
            .send(Message::text(message.to_string()))
            .await
            .expect("sent");
    }

    while let Some(Ok(Message::Text(text))) = stream.next().await {
        let _ = got.send(serde_json::from_str(&text).expect("JSON"));
    }
}

#[tokio::test]
async fn a_user_watches_takes_over_and_gives_back() {
    let _ = thingy_proto::https::crypto_provider().install_default();
    let dir = tempfile::tempdir().expect("a folder");
    let program = dir.path().join("agent-browser");
    std::fs::write(&program, FAKE).expect("the fake");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("runs");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    std::fs::write(dir.path().join("port"), port.to_string()).expect("the port");
    let devtools = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let chrome_port = devtools.local_addr().expect("an address").port();
    std::fs::write(dir.path().join("devtools"), chrome_port.to_string()).expect("the port");
    let stuck = Arc::new(AtomicBool::new(false));
    let dies = Arc::new(Notify::new());
    let chrome_runs = tokio::spawn(chrome_pages(devtools, stuck.clone(), dies.clone()));
    let (got, mut page) = mpsc::unbounded_channel();
    let serving = tokio::spawn(pictures(listener, got));

    let db = TestDb::new().await.expect("test database");
    let host = BrowserHost {
        program,
        root: dir.path().join("profiles"),
        patience: Duration::from_millis(300),
    };
    let app = App::new(
        db.store().await.expect("test store"),
        Arc::new(NoModel),
        AgentLlmConfig::new("openai:test".parse().expect("a valid model")),
        ServerTools {
            browser: Some(host),
            ..ServerTools::default()
        },
        ModelChoices::only("openai:test".parse().expect("a valid model")),
    );
    let apps = http::Local::start(app.clone(), &SecretKey::generate(), Pulse::manual())
        .await
        .expect("the apps' HTTP starts");
    let key = SecretKey::from_bytes(&[3; 32]);
    let user = app
        .sign_in(&key.public())
        .await
        .expect("signing in")
        .expect("admitted");
    let chat = Uuid::new_v4();
    let browser = app
        .browsers
        .of(user.user.id(), &chat.to_string())
        .expect("the server has a browser");
    let client = Client::new(apps.url(), key).expect("a client");
    let (mut up, mut said) = client
        .duplex(&WatchBrowser {
            session_id: Some(chat),
            stuck: true,
            dialogs: true,
        })
        .await
        .expect("watching");
    let mut next = async || said.next().await.expect("no error").expect("an event");

    let field = async || {
        client
            .call(&GetBrowserField { session_id: chat })
            .await
            .expect("the field")
    };

    // Nothing is open yet, and a lock an earlier Chrome left does not stop the first page.
    assert_eq!(next().await, BrowserEvent::Control { user: false });
    assert_eq!(next().await, BrowserEvent::Closed {});
    assert!(browser.command(json!(["snapshot"])).await.is_err());
    assert_eq!(field().await, BrowserField::None {});
    std::fs::create_dir_all(&browser.chrome.profile).expect("a profile");
    let lock = browser.chrome.profile.join(chrome::LOCKS[0]);
    std::os::unix::fs::symlink("gone-1", &lock).expect("a stale lock");
    browser
        .open("https://example.com/login")
        .await
        .expect("opens");
    assert!(lock.symlink_metadata().is_err());

    // Another chat has a page of its own, in the same Chrome, and this one shows nothing of it.
    let other = app
        .browsers
        .of(user.user.id(), "another chat")
        .expect("the server has a browser");
    assert!(other.command(json!(["snapshot"])).await.is_err());
    other.open("https://example.org/").await.expect("opens");
    assert!(Arc::ptr_eq(&other.chrome, &browser.chrome));
    let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
    let chrome = format!("{} ", browser.chrome.session);
    let started = log
        .lines()
        .filter(|line| line.starts_with(&chrome) && line.contains("about:blank"));
    assert_eq!(started.count(), 1, "{log}");

    // The agent's typed text stays on the server.
    let url = "https://example.com/login".to_owned();
    assert_eq!(next().await, BrowserEvent::Page { url: url.clone() });
    let BrowserEvent::Frame { frame } = next().await else {
        panic!("a frame comes after the address");
    };
    assert_eq!((frame.seq, frame.width, frame.height), (7, 800, 600));
    assert_eq!(frame.jpeg, [0xff, 0xd8, 0xff]);

    // Typing counts only once the user has the browser.
    let text = |text: &str| BrowserInput::Text { text: text.into() };
    up.send(&text("early")).await.expect("sent");
    up.send(&BrowserInput::Drawn { seq: 7 })
        .await
        .expect("sent");
    up.send(&BrowserInput::TakeOver {}).await.expect("sent");
    up.send(&text("é")).await.expect("sent");
    assert_eq!(page.recv().await.expect("an ack")["type"], "ack");
    assert_eq!(page.recv().await.expect("a key")["text"], "é");
    assert_eq!(next().await, BrowserEvent::Control { user: true });

    // A phone asks what its keyboard would type into while the user has the page.
    assert_eq!(field().await, BrowserField::Password {});

    // A box that blocks the page asks the user, who answers it.
    std::fs::write(dir.path().join("dialog"), "Sure?").expect("a box");
    let message = Some("Sure?".to_owned());
    assert_eq!(next().await, BrowserEvent::Dialog { message });
    up.send(&BrowserInput::AnswerDialog { accept: true })
        .await
        .expect("sent");
    assert_eq!(next().await, BrowserEvent::Dialog { message: None });
    let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
    assert!(log.contains(r#"["dialog", "accept"]"#), "{log}");

    // Chrome dies, which its pictures do not say. The page comes back while the
    // user still has it.
    dies.notify_one();
    assert_eq!(next().await, BrowserEvent::Stuck {});
    assert_eq!(next().await, BrowserEvent::Page { url });
    assert!(matches!(next().await, BrowserEvent::Frame { .. }));

    // The agent waits for the user, and reads nothing meanwhile.
    let command = browser.command(json!(["snapshot"]));
    tokio::pin!(command);
    assert!(futures::poll!(&mut command).is_pending());
    let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
    assert!(!log.contains("snapshot"), "{log}");

    up.send(&BrowserInput::HandBack {}).await.expect("sent");
    assert_eq!(next().await, BrowserEvent::Control { user: false });
    command.await.expect("the command runs once it is back");

    // A page that crashes again at once stays closed. An app that goes away
    // gives the browser back too.
    up.send(&BrowserInput::TakeOver {}).await.expect("sent");
    assert_eq!(next().await, BrowserEvent::Control { user: true });
    dies.notify_one();
    assert_eq!(next().await, BrowserEvent::Stuck {});
    up.finish().expect("finished");
    let told = browser.command(json!(["snapshot"])).await;
    assert_eq!(told.expect_err("it is closed"), STUCK);
    browser
        .open("https://example.com/login")
        .await
        .expect("opens");
    browser
        .command(json!(["snapshot"]))
        .await
        .expect("the agent goes on");

    // A page that stops responding closes, and the command that runs in it ends at once.
    let (_up, mut said) = client
        .duplex(&WatchBrowser {
            session_id: Some(chat),
            stuck: true,
            dialogs: true,
        })
        .await
        .expect("watching");
    std::fs::write(dir.path().join("hangs"), "").expect("the page hangs");
    stuck.store(true, Ordering::SeqCst);
    let told = browser
        .command(json!(["snapshot"]))
        .await
        .expect_err("the page hangs");
    assert_eq!(told, STUCK);
    while said.next().await.expect("no error").expect("an event") != (BrowserEvent::Stuck {}) {}
    let told = browser.command(json!(["snapshot"])).await;
    assert_eq!(told.expect_err("it is closed"), STUCK);

    // The user opens it again where it was, and closes it.
    std::fs::remove_file(dir.path().join("hangs")).expect("a new page");
    stuck.store(false, Ordering::SeqCst);
    let act = async |act| {
        let used = UseBrowserPage {
            session_id: chat,
            act,
        };
        client.call(&used).await.expect("done");
    };
    act(BrowserPageAct::Reopen {}).await;
    let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
    let last = log.lines().rfind(|line| line.contains("\"open\""));
    assert!(
        last.is_some_and(|line| line.contains("example.com/login")),
        "{log}"
    );
    act(BrowserPageAct::Reload {}).await;
    browser.command(json!(["snapshot"])).await.expect("open");
    act(BrowserPageAct::Close {}).await;
    let told = browser.command(json!(["snapshot"])).await;
    assert!(told.expect_err("closed").contains("No page is open"));
    chrome_runs.abort();
    serving.abort();
}

/// Chrome's pages: each says it answers until `stuck`. Its own socket, which
/// tells of tabs, ends when it `dies`.
async fn chrome_pages(listener: TcpListener, stuck: Arc<AtomicBool>, dies: Arc<Notify>) {
    while let Ok((socket, _)) = listener.accept().await {
        let (stuck, dies) = (stuck.clone(), dies.clone());
        tokio::spawn(async move {
            // What is not a page's socket, such as the list of tabs, gets no answer.
            let Ok(mut page) = tokio_tungstenite::accept_async(socket).await else {
                return;
            };

            while let Some(Ok(Message::Text(text))) = page.next().await {
                let asked: Value = serde_json::from_str(&text).expect("JSON");

                if asked["method"] == "Target.setDiscoverTargets" {
                    return dies.notified().await;
                }

                if stuck.load(Ordering::SeqCst) {
                    continue;
                }

                let answer = json!({ "id": asked["id"], "result": {} });
                let _ = page.send(Message::text(answer.to_string())).await;
            }
        });
    }
}
