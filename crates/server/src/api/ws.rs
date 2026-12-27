//! Multiplexed msgpack-over-WebSocket transport at `/v1/ws`.
//!
//! Uses the same `Service`, `Router`, session tokens, and `Events` hub as HTTP,
//! allowing browser and desktop webviews to run unary calls, server streams,
//! duplex streams, and `AppEvent` pushes over a single connection.

use crate::{
    account::guest,
    api::{
        http::{Caller, Refused, Service},
        router::{Answer, Kind, UpFrames},
    },
    protocol::{
        ApiError, Platform,
        http::{self, ERR, MAX_FRAME, OK, Refusal},
    },
    push::Device,
};
use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use std::{collections::HashMap, io, sync::Arc};
use tokio::sync::mpsc;
use tokio_util::{codec::FramedRead, io::StreamReader, task::AbortOnDropHandle};

/// Bounded outgoing WebSocket message queue per connection.
const OUTBOUND_QUEUE: usize = 128;
/// Bounded uplink frame queue per active duplex request.
const DUPLEX_QUEUE: usize = 32;
/// Maximum concurrent in-flight streaming/duplex requests per socket.
const MAX_INFLIGHT: usize = 32;

/// A binary msgpack message sent from a WebSocket client to the server.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsClientMessage {
    /// Authenticate or refresh the session token for this socket.
    Auth {
        token: String,
        #[serde(default)]
        platform: Option<String>,
        #[serde(default)]
        after: Option<i64>,
    },
    /// Start a `Call`, `Stream`, or `Duplex` request.
    Request { id: u32, op: String, body: ByteBuf },
    /// Send a follow-up frame on an active `Duplex` request.
    Chunk {
        id: u32,
        body: ByteBuf,
        #[serde(default)]
        end: bool,
    },
    /// Cancel an active `Stream` or `Duplex` request.
    Cancel { id: u32 },
    /// Application-level keepalive.
    Ping {},
}

/// A binary msgpack message sent from the server to a WebSocket client.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsServerMessage {
    /// Sent after a valid `Auth` message.
    Authed {
        server: String,
        key: String,
        guest: bool,
    },
    /// Sent when `Auth` fails or the token/key is refused.
    AuthError {
        status: u16,
        refused: Option<String>,
        error: ApiError,
    },
    /// Single reply to a `Call` request.
    Reply { id: u32, body: ByteBuf },
    /// One item in a `Stream` or `Duplex` reply.
    Frame { id: u32, body: ByteBuf },
    /// End of a `Stream` or `Duplex` reply.
    Done { id: u32 },
    /// Error for a request `id`.
    Error {
        id: u32,
        status: u16,
        refused: Option<String>,
        error: ApiError,
    },
    /// One `AppEvent` encoded as named msgpack bytes.
    Event { body: ByteBuf },
    /// Reply to `Ping`.
    Pong {},
}

struct ActiveStream {
    _task: AbortOnDropHandle<()>,
    duplex: Option<mpsc::Sender<io::Result<Bytes>>>,
}

struct AuthState {
    token: String,
    platform: Option<Platform>,
}

/// Upgrades a `GET /v1/ws` request to a multiplexed msgpack WebSocket.
pub(crate) async fn upgrade(State(service): State<Arc<Service>>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |socket| serve(service, socket))
}

async fn serve(service: Arc<Service>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<WsServerMessage>(OUTBOUND_QUEUE);

    let writer = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            let Ok(bytes) = http::encode(&msg) else {
                continue;
            };

            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                break;
            }
        }
    });

    let mut auth: Option<AuthState> = None;
    let mut events_task: Option<AbortOnDropHandle<()>> = None;
    let mut active: HashMap<u32, ActiveStream> = HashMap::new();
    let (done_tx, mut done_rx) = mpsc::channel::<u32>(MAX_INFLIGHT);

    loop {
        tokio::select! {
            Some(finished_id) = done_rx.recv() => {
                active.remove(&finished_id);
            }
            next = stream.next() => {
                let Some(Ok(message)) = next else {
                    break;
                };

                match message {
                    Message::Binary(bytes) => {
                        let Ok(client_msg) = http::decode::<WsClientMessage>(&bytes) else {
                            let _ = out_tx.send(WsServerMessage::AuthError {
                                status: 400,
                                refused: None,
                                error: ApiError::bad_request("invalid websocket frame"),
                            }).await;
                            continue;
                        };

                        handle_message(
                            &service,
                            &out_tx,
                            &done_tx,
                            &mut auth,
                            &mut events_task,
                            &mut active,
                            client_msg,
                        )
                        .await;
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                    Message::Close(_) => break,
                    Message::Text(_) => {
                        let _ = out_tx.send(WsServerMessage::AuthError {
                            status: 400,
                            refused: None,
                            error: ApiError::bad_request("websocket frames must be binary msgpack"),
                        }).await;
                    }
                }
            }
        }
    }

    drop(events_task);
    active.clear();
    drop(out_tx);
    let _ = writer.await;
}

async fn handle_message(
    service: &Arc<Service>,
    out_tx: &mpsc::Sender<WsServerMessage>,
    done_tx: &mpsc::Sender<u32>,
    auth: &mut Option<AuthState>,
    events_task: &mut Option<AbortOnDropHandle<()>>,
    active: &mut HashMap<u32, ActiveStream>,
    msg: WsClientMessage,
) {
    match msg {
        WsClientMessage::Ping {} => {
            let _ = out_tx.send(WsServerMessage::Pong {}).await;
        }
        WsClientMessage::Auth {
            token,
            platform,
            after,
        } => {
            let parsed_platform = platform
                .as_deref()
                .and_then(|text| text.parse::<Platform>().ok());

            match service.admit_token(&token, parsed_platform, false).await {
                Ok(caller) => {
                    let (key, guest) = match &caller {
                        Caller::SignedIn(cx) => (cx.key.to_string(), false),
                        Caller::Guest { key, .. } => (key.to_string(), true),
                    };
                    *auth = Some(AuthState {
                        token,
                        platform: parsed_platform,
                    });
                    let _ = out_tx
                        .send(WsServerMessage::Authed {
                            server: service.server.to_string(),
                            key,
                            guest,
                        })
                        .await;

                    if let Caller::SignedIn(cx) = caller {
                        if events_task.is_none() || after.is_some() {
                            let device = Device {
                                user: cx.user,
                                key: cx.key,
                                kind: cx.device,
                            };
                            let mut stream = service.events.open(device, after);
                            let tx = out_tx.clone();
                            *events_task = Some(AbortOnDropHandle::new(tokio::spawn(async move {
                                while let Some(frame) = stream.next().await {
                                    if frame.len() <= 4 {
                                        continue;
                                    }

                                    let body = ByteBuf::from(frame[4..].to_vec());

                                    if tx.send(WsServerMessage::Event { body }).await.is_err() {
                                        break;
                                    }
                                }
                            })));
                        }
                    } else {
                        *events_task = None;
                    }
                }
                Err(refused) => {
                    let (status, reason, error) = refusal_parts(refused);
                    let _ = out_tx
                        .send(WsServerMessage::AuthError {
                            status,
                            refused: reason,
                            error,
                        })
                        .await;
                }
            }
        }
        WsClientMessage::Request { id, op, body } => {
            let Some(auth_state) = auth.as_ref() else {
                let _ = out_tx
                    .send(WsServerMessage::Error {
                        id,
                        status: 401,
                        refused: None,
                        error: ApiError::Unauthorized {},
                    })
                    .await;
                return;
            };

            let Some(&parsed_op) = service.ops.get(&op) else {
                let _ = out_tx
                    .send(WsServerMessage::Error {
                        id,
                        status: 400,
                        refused: None,
                        error: ApiError::bad_request(format!("{op} is not a request")),
                    })
                    .await;
                return;
            };

            let caller = match service
                .admit_token(&auth_state.token, auth_state.platform, false)
                .await
            {
                Ok(caller) => caller,
                Err(refused) => {
                    let (status, reason, error) = refusal_parts(refused);
                    let _ = out_tx
                        .send(WsServerMessage::Error {
                            id,
                            status,
                            refused: reason,
                            error,
                        })
                        .await;
                    return;
                }
            };

            let Some(permit) = service.permit() else {
                let _ = out_tx
                    .send(WsServerMessage::Error {
                        id,
                        status: 503,
                        refused: None,
                        error: ApiError::Internal {},
                    })
                    .await;
                return;
            };

            let kind = service.router.kind(parsed_op);
            let (up, duplex_tx): (Option<UpFrames>, Option<mpsc::Sender<io::Result<Bytes>>>) =
                if kind == Some(Kind::Duplex) {
                    let (tx, rx) = mpsc::channel::<io::Result<Bytes>>(DUPLEX_QUEUE);
                    let rx_stream = futures::stream::unfold(rx, |mut rx| async move {
                        rx.recv().await.map(|item| (item, rx))
                    })
                    .boxed();
                    let frames = FramedRead::new(StreamReader::new(rx_stream), http::codec());
                    (Some(frames), Some(tx))
                } else {
                    (None, None)
                };

            let service = service.clone();
            let out = out_tx.clone();
            let done = done_tx.clone();
            let first = Bytes::from(body.into_vec());

            if active.len() >= MAX_INFLIGHT {
                drop(permit);
                let _ = out
                    .send(WsServerMessage::Error {
                        id,
                        status: 503,
                        refused: None,
                        error: ApiError::Internal {},
                    })
                    .await;
                return;
            }

            let task = tokio::spawn(async move {
                let _permit = permit;
                let answer = match caller {
                    Caller::SignedIn(cx) => service.router.dispatch(parsed_op, cx, first, up).await,
                    Caller::Guest { key, platform } => Answer::Once(
                        guest::call(&service.app, key, platform, parsed_op, &first).await,
                    ),
                };

                match answer {
                    Answer::Once(Ok(reply)) => {
                        let _ = out
                            .send(WsServerMessage::Reply {
                                id,
                                body: ByteBuf::from(reply),
                            })
                            .await;
                    }
                    Answer::Once(Err(error)) => {
                        let _ = out
                            .send(WsServerMessage::Error {
                                id,
                                status: http::status(&error),
                                refused: None,
                                error,
                            })
                            .await;
                    }
                    Answer::Frames(mut frames) => {
                        let mut errored = false;

                        while let Some(frame) = frames.next().await {
                            if frame.len() < 5 {
                                continue;
                            }

                            let tag = frame[4];
                            let payload = &frame[5..];

                            if tag == OK {
                                if out
                                    .send(WsServerMessage::Frame {
                                        id,
                                        body: ByteBuf::from(payload.to_vec()),
                                    })
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            } else if tag == ERR {
                                let error = http::decode::<ApiError>(payload)
                                    .unwrap_or(ApiError::Internal {});
                                let _ = out
                                    .send(WsServerMessage::Error {
                                        id,
                                        status: http::status(&error),
                                        refused: None,
                                        error,
                                    })
                                    .await;
                                errored = true;
                                break;
                            }
                        }

                        if !errored {
                            let _ = out.send(WsServerMessage::Done { id }).await;
                        }
                    }
                }

                let _ = done.send(id).await;
            });

            active.insert(
                id,
                ActiveStream {
                    _task: AbortOnDropHandle::new(task),
                    duplex: duplex_tx,
                },
            );
        }
        WsClientMessage::Chunk { id, body, end } => {
            if let Some(entry) = active.get_mut(&id) {
                if let Some(tx) = entry.duplex.as_ref()
                    && !body.is_empty()
                {
                    let framed = http::length_prefixed(&body);
                    let _ = tx.send(Ok(framed)).await;
                }

                if end {
                    entry.duplex = None;
                }
            }
        }
        WsClientMessage::Cancel { id } => {
            active.remove(&id);
        }
    }
}

fn refusal_parts(refused: Refused) -> (u16, Option<String>, ApiError) {
    match refused {
        Refused::Stale => (401, None, ApiError::Unauthorized {}),
        Refused::Key(reason) => {
            let label: &'static str = Into::<&'static str>::into(reason);
            let status = match reason {
                Refusal::Revoked | Refusal::NotInvited => 403,
            };
            (status, Some(label.to_owned()), ApiError::Unauthorized {})
        }
        Refused::Busy => (503, None, ApiError::Internal {}),
    }
}
