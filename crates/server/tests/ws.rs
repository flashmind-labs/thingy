//! End-to-end tests for the `/v1/ws` multiplexed msgpack WebSocket endpoint.

use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use futures::{SinkExt, StreamExt};
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thingy_server::{
    agent::models::ModelChoices,
    api::http,
    app::{App, ServerTools},
    protocol::{
        AppEvent, Health, ListSessions, Session,
        http::{
            self as wire, SERVER_PATH, SESSION_PATH, ServerInfo, SessionStart, SessionToken,
            WS_PATH, session_message,
        },
    },
    push::Pulse,
    store::TestDb,
};
use tokio::time::timeout;
use tokio_tungstenite::{connect_async, tungstenite::Message};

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
        unreachable!("ws tests make no model calls")
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMsg {
    Auth {
        token: String,
        platform: Option<String>,
        after: Option<i64>,
    },
    Request {
        id: u32,
        op: String,
        body: ByteBuf,
    },
    Ping {},
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMsg {
    Authed {
        server: String,
        key: String,
        guest: bool,
    },
    Reply {
        id: u32,
        body: ByteBuf,
    },
    Error {
        id: u32,
        status: u16,
    },
    Event {
        body: ByteBuf,
    },
    Pong {},
}

#[tokio::test]
async fn ws_auth_call_ping_and_events() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let app = App::new(
        store,
        Arc::new(NoModel),
        AgentLlmConfig::new("openai:test".parse().expect("valid model")),
        ServerTools::default(),
        ModelChoices::only("openai:test".parse().expect("valid model")),
    );
    let pulse = Pulse::manual();
    let server_key = SecretKey::generate();
    let local = http::Local::start(app.clone(), &server_key, pulse)
        .await
        .expect("local http starts");

    let device_key = SecretKey::generate();
    app.sign_in(&device_key.public())
        .await
        .expect("sign in")
        .expect("admitted");

    let client = thingy_proto::https::client().build().unwrap();
    let info_bytes = client
        .get(format!("{}{}", local.url(), SERVER_PATH))
        .send()
        .await
        .expect("server info")
        .bytes()
        .await
        .expect("bytes");
    let info: ServerInfo = wire::decode(&info_bytes).expect("decode ServerInfo");

    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let sig = device_key.sign(&session_message(
        &server_key.public(),
        &device_key.public(),
        at,
    ));
    let start = SessionStart {
        key: device_key.public().to_string(),
        at,
        signature: sig.to_bytes().to_vec(),
    };
    let token_bytes = client
        .post(format!("{}{}", local.url(), SESSION_PATH))
        .header("content-type", wire::CONTENT_TYPE)
        .body(wire::encode(&start).expect("encode start"))
        .send()
        .await
        .expect("session start")
        .bytes()
        .await
        .expect("token bytes");
    let session: SessionToken = wire::decode(&token_bytes).expect("decode token");

    let ws_url = format!("{}{}", local.url().replace("http://", "ws://"), WS_PATH);
    let (mut ws, _) = connect_async(&ws_url).await.expect("ws connect");

    // Unauthenticated request returns 401.
    ws.send(Message::Binary(
        wire::encode(&ClientMsg::Request {
            id: 1,
            op: "Health".to_owned(),
            body: ByteBuf::from(wire::encode(&Health {}).unwrap()),
        })
        .unwrap()
        .into(),
    ))
    .await
    .unwrap();
    let msg = recv_server_msg(&mut ws).await;
    match msg {
        ServerMsg::Error { id, status } => {
            assert_eq!(id, 1);
            assert_eq!(status, 401);
        }
        other => panic!("expected 401 error, got {other:?}"),
    }

    // Authenticate with session token.
    ws.send(Message::Binary(
        wire::encode(&ClientMsg::Auth {
            token: session.token.expose().to_owned(),
            platform: Some("macos".to_owned()),
            after: None,
        })
        .unwrap()
        .into(),
    ))
    .await
    .unwrap();
    let msg = recv_server_msg(&mut ws).await;
    match msg {
        ServerMsg::Authed { server, key, guest } => {
            assert_eq!(server, info.id);
            assert_eq!(key, device_key.public().to_string());
            assert!(!guest);
        }
        other => panic!("expected Authed, got {other:?}"),
    }

    // Ping -> Pong.
    ws.send(Message::Binary(
        wire::encode(&ClientMsg::Ping {}).unwrap().into(),
    ))
    .await
    .unwrap();
    loop {
        match recv_server_msg(&mut ws).await {
            ServerMsg::Pong {} => break,
            ServerMsg::Event { body } => {
                let _ev: AppEvent = wire::decode(&body).expect("valid AppEvent");
            }
            other => panic!("expected Pong or Event, got {other:?}"),
        }
    }

    // Authenticated unary call: ListSessions.
    ws.send(Message::Binary(
        wire::encode(&ClientMsg::Request {
            id: 2,
            op: "ListSessions".to_owned(),
            body: ByteBuf::from(wire::encode(&ListSessions {}).unwrap()),
        })
        .unwrap()
        .into(),
    ))
    .await
    .unwrap();
    loop {
        match recv_server_msg(&mut ws).await {
            ServerMsg::Reply { id, body } => {
                assert_eq!(id, 2);
                let sessions: Vec<Session> = wire::decode(&body).expect("decode sessions");
                assert!(sessions.is_empty());
                break;
            }
            ServerMsg::Event { body } => {
                let _ev: AppEvent = wire::decode(&body).expect("valid AppEvent");
            }
            other => panic!("expected Reply or Event, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn ws_auth_does_not_claim_unowned_server() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("test store");
    let app = App::new(
        store,
        Arc::new(NoModel),
        AgentLlmConfig::new("openai:test".parse().expect("valid model")),
        ServerTools::default(),
        ModelChoices::only("openai:test".parse().expect("valid model")),
    );
    let pulse = Pulse::manual();
    let server_key = SecretKey::generate();
    let local = http::Local::start(app.clone(), &server_key, pulse)
        .await
        .expect("local http starts");

    let browser_key = SecretKey::generate();
    let client = thingy_proto::https::client().build().unwrap();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let sig = browser_key.sign(&session_message(
        &server_key.public(),
        &browser_key.public(),
        at,
    ));
    let start = SessionStart {
        key: browser_key.public().to_string(),
        at,
        signature: sig.to_bytes().to_vec(),
    };
    let token_bytes = client
        .post(format!("{}{}", local.url(), SESSION_PATH))
        .header("content-type", wire::CONTENT_TYPE)
        .body(wire::encode(&start).expect("encode start"))
        .send()
        .await
        .expect("session start")
        .bytes()
        .await
        .expect("token bytes");
    let session: SessionToken = wire::decode(&token_bytes).expect("decode token");

    let ws_url = format!("{}{}", local.url().replace("http://", "ws://"), WS_PATH);
    let (mut ws, _) = connect_async(&ws_url).await.expect("ws connect");

    ws.send(Message::Binary(
        wire::encode(&ClientMsg::Auth {
            token: session.token.expose().to_owned(),
            platform: Some("macos".to_owned()),
            after: None,
        })
        .unwrap()
        .into(),
    ))
    .await
    .unwrap();

    match recv_server_msg(&mut ws).await {
        ServerMsg::Authed { guest, .. } => {
            assert!(
                guest,
                "unlinked browser must stay a guest on an unowned server"
            );
        }
        other => panic!("expected Authed, got {other:?}"),
    }

    assert!(
        app.instance_owner().await.expect("owner lookup").is_none(),
        "browser websocket auth must not claim an unowned server"
    );
}

async fn recv_server_msg(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> ServerMsg {
    let frame = timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("ws receive timeout")
        .expect("ws stream open")
        .expect("ws message ok");
    match frame {
        Message::Binary(bytes) => wire::decode(&bytes).expect("decode ServerMsg"),
        other => panic!("expected binary frame, got {other:?}"),
    }
}
