//! End-to-end tests for the `/v1/ws` multiplexed msgpack WebSocket endpoint.

mod common;

use common::NoModel;
use flashmind::types::AgentLlmConfig;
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

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMsg {
    Auth {
        token: String,
        platform: Option<String>,
        after: Option<i64>,
        zstd: bool,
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
    Zstd {
        #[serde(rename = "body")]
        _body: ByteBuf,
    },
    Pong {},
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A server with no owner, and what a device needs to talk to it.
struct Server {
    _db: TestDb,
    app: Arc<App>,
    key: SecretKey,
    local: http::Local,
}

impl Server {
    async fn start() -> Self {
        let db = TestDb::new().await.expect("test database");
        let store = db.store().await.expect("test store");
        let app = App::new(
            store,
            Arc::new(NoModel),
            AgentLlmConfig::new("openai:test".parse().expect("valid model")),
            ServerTools::default(),
            ModelChoices::only("openai:test".parse().expect("valid model")),
        );
        let key = SecretKey::generate();
        let local = http::Local::start(app.clone(), &key, Pulse::manual())
            .await
            .expect("local http starts");

        Self {
            _db: db,
            app,
            key,
            local,
        }
    }

    /// Buys `device` a session token and opens a socket that has not used it yet.
    async fn connect(&self, device: &SecretKey) -> (SessionToken, Socket) {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let sig = device.sign(&session_message(&self.key.public(), &device.public(), at));
        let start = SessionStart {
            key: device.public().to_string(),
            at,
            signature: sig.to_bytes().to_vec(),
        };
        let token = thingy_proto::https::client()
            .build()
            .unwrap()
            .post(format!("{}{}", self.local.url(), SESSION_PATH))
            .header("content-type", wire::CONTENT_TYPE)
            .body(wire::encode(&start).expect("encode start"))
            .send()
            .await
            .expect("session start")
            .bytes()
            .await
            .expect("token bytes");
        let url = format!(
            "{}{}",
            self.local.url().replace("http://", "ws://"),
            WS_PATH
        );
        let (ws, _) = connect_async(&url).await.expect("ws connect");

        (wire::decode(&token).expect("decode token"), ws)
    }
}

#[tokio::test]
async fn the_socket_signs_in_and_claims_nothing() {
    {
        let server = Server::start().await;
        let device_key = SecretKey::generate();
        server
            .app
            .sign_in(&device_key.public())
            .await
            .expect("sign in")
            .expect("admitted");

        let info_bytes = thingy_proto::https::client()
            .build()
            .unwrap()
            .get(format!("{}{}", server.local.url(), SERVER_PATH))
            .send()
            .await
            .expect("server info")
            .bytes()
            .await
            .expect("bytes");
        let info: ServerInfo = wire::decode(&info_bytes).expect("decode ServerInfo");
        let (session, mut ws) = server.connect(&device_key).await;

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
                zstd: false,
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

    {
        let server = Server::start().await;
        let (session, mut ws) = server.connect(&SecretKey::generate()).await;

        ws.send(Message::Binary(
            wire::encode(&ClientMsg::Auth {
                token: session.token.expose().to_owned(),
                platform: Some("macos".to_owned()),
                after: None,
                zstd: false,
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
            server
                .app
                .instance_owner()
                .await
                .expect("owner lookup")
                .is_none(),
            "browser websocket auth must not claim an unowned server"
        );
    }
}

async fn recv_server_msg(ws: &mut Socket) -> ServerMsg {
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
