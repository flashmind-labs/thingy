use super::*;
use crate::{
    agent::models::ModelChoices,
    api::http,
    app::{App, ServerTools},
    protocol::{BrowserEvent, BrowserInput, WatchBrowser, client::Client},
    push::Pulse,
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use futures::{SinkExt, StreamExt};
use iroh::SecretKey;
use std::os::unix::fs::PermissionsExt;
use tokio::{
    net::TcpListener,
    sync::mpsc,
    time::{Instant, sleep_until},
};
use tokio_tungstenite::tungstenite::Message;

/// Stands in for `agent-browser batch`: it logs each command, and Chrome runs
/// from an `open` to a `close`.
const FAKE: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
at = lambda name: os.path.join(here, name)
command = json.load(sys.stdin)[0]
with open(at("log"), "a") as log:
    log.write(json.dumps(command) + "\n")
result = {}
if command[0] == "open":
    open(at("running"), "w").close()
elif command[0] == "close":
    if os.path.exists(at("running")): os.remove(at("running"))
elif command[:2] == ["stream", "status"]:
    result = {"connected": os.path.exists(at("running")), "port": int(open(at("port")).read())}
print(json.dumps([{"command": command, "error": None, "result": result, "success": True}]))
"#;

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
        unreachable!("the browser tests make no model calls")
    }
}

/// Serves one viewer: an agent's command that typed a secret, then a frame.
/// Passes on what the viewer sends.
async fn pictures(listener: TcpListener, got: mpsc::UnboundedSender<Value>) {
    let (socket, _) = listener.accept().await.expect("a viewer");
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
    let dir = tempfile::tempdir().expect("a folder");
    let program = dir.path().join("agent-browser");
    std::fs::write(&program, FAKE).expect("the fake");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("runs");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    std::fs::write(dir.path().join("port"), port.to_string()).expect("the port");
    let (got, mut page) = mpsc::unbounded_channel();
    let serving = tokio::spawn(pictures(listener, got));

    let db = TestDb::new().await.expect("test database");
    let host = BrowserHost {
        program,
        root: dir.path().join("profiles"),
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
    let browser = app
        .browsers
        .of(user.user.id())
        .expect("the server has a browser");
    let client = Client::new(apps.url(), key).expect("a client");
    let (mut up, mut said) = client.duplex(&WatchBrowser {}).await.expect("watching");
    let mut next = async || said.next().await.expect("no error").expect("an event");

    // Nothing is open yet, and a lock an earlier Chrome left does not stop the first page.
    assert_eq!(next().await, BrowserEvent::Control { user: false });
    assert_eq!(next().await, BrowserEvent::Closed {});
    assert!(browser.command(json!(["snapshot"])).await.is_err());
    std::fs::create_dir_all(&browser.profile).expect("a profile");
    let lock = browser.profile.join(LOCKS[0]);
    std::os::unix::fs::symlink("gone-1", &lock).expect("a stale lock");
    browser
        .open("https://example.com/login")
        .await
        .expect("opens");
    assert!(lock.symlink_metadata().is_err());

    // The agent's typed text stays on the server.
    let url = "https://example.com/login".to_owned();
    assert_eq!(next().await, BrowserEvent::Page { url });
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

    // The agent waits for the user, and reads nothing meanwhile.
    let command = browser.command(json!(["snapshot"]));
    tokio::pin!(command);
    tokio::select! {
        _ = &mut command => panic!("a command ran while the user had the browser"),
        () = sleep_until(Instant::now() + Duration::from_millis(200)) => {}
    }
    let log = std::fs::read_to_string(dir.path().join("log")).expect("the log");
    assert!(!log.contains("snapshot"), "{log}");

    up.send(&BrowserInput::HandBack {}).await.expect("sent");
    assert_eq!(next().await, BrowserEvent::Control { user: false });
    command.await.expect("the command runs once it is back");

    // An app that goes away gives the browser back too.
    up.send(&BrowserInput::TakeOver {}).await.expect("sent");
    assert_eq!(next().await, BrowserEvent::Control { user: true });
    up.finish().expect("finished");
    browser
        .command(json!(["snapshot"]))
        .await
        .expect("the agent goes on");
    serving.abort();
}
