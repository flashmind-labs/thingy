//! WebSocket streams over the listeners' own connection, so their address is checked.
//!
//! Many speak JSON-RPC or something like it: a request sent has an `id`, and the first message with
//! that `id` and a `result` or an `error` is its reply. A reply is no event, and one with an error
//! ends the connection, which would otherwise stay open and say nothing.

use super::{
    Template, WebSocketSource,
    adapter::{Adapter, Dial, Failure, MAX_MESSAGE, Messages},
    http::sign,
};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use reqwest::StatusCode;
use secrecy::ExposeSecret;
use serde_json::Value;
use tokio::time::timeout;
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{Error, Message as Frame, client::IntoClientRequest, protocol::WebSocketConfig},
};

pub(super) struct WebSocketAdapter(pub(super) WebSocketSource);

#[async_trait]
impl Adapter for WebSocketAdapter {
    async fn open(&mut self, dial: &mut Dial<'_>) -> Result<Messages, Failure> {
        let mut url = self.0.url.clone();
        let headers = sign(self.0.auth.as_ref(), &mut url, dial)?;
        let host = url.host_str().ok_or(Failure::Settings)?;
        let port = url.port_or_known_default().unwrap_or(443);
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| Failure::Settings)?;
        request.headers_mut().extend(headers);

        let stream = dial.network.connect(host, port).await?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let opening = client_async_with_config(request, stream, Some(config));
        let (mut socket, _) = timeout(dial.idle, opening)
            .await
            .map_err(|_| Failure::Silent)?
            .map_err(refusal)?;

        let mut asked = Vec::new();

        for message in &self.0.send {
            let filled = message.fill(|secret| dial.secret(secret, &[host]))?;
            asked.extend(Asked::of(message));
            socket
                .send(Frame::text(filled.expose_secret()))
                .await
                .map_err(|_| Failure::Closed)?;
        }

        let idle = dial.idle;
        Ok(async_stream::try_stream! {
            // A quiet server is asked once whether it is still there.
            let mut pinged = false;

            loop {
                let frame = match timeout(idle / 2, socket.next()).await {
                    Ok(Some(frame)) => frame.map_err(ended)?,
                    Ok(None) => Err(Failure::Closed)?,
                    Err(_) if pinged => Err(Failure::Silent)?,
                    Err(_) => {
                        pinged = true;
                        socket
                            .send(Frame::Ping(Default::default()))
                            .await
                            .map_err(|_| Failure::Closed)?;
                        continue;
                    }
                };
                pinged = false;

                match frame {
                    Frame::Text(text) => match reply(&mut asked, &text)? {
                        Reply::Taken => {}
                        Reply::None => yield text.to_string(),
                    },
                    Frame::Close(_) => Err(Failure::Closed)?,
                    // tungstenite answers pings itself.
                    _ => {}
                }
            }
        }
        .boxed())
    }
}

/// A request sent to the server that it has not answered.
struct Asked {
    id: Value,
    /// Whether it holds a secret, so that an error is a refused sign-in.
    signs_in: bool,
}

impl Asked {
    /// `None` for a message without an `id`, which gets no reply that could be told apart.
    fn of(message: &Template) -> Option<Self> {
        let sent: Value = serde_json::from_str(message.as_ref()).ok()?;
        let id = sent.get("id").filter(|id| !id.is_null())?.clone();
        Some(Self {
            id,
            signs_in: !message.secrets().is_empty(),
        })
    }
}

enum Reply {
    /// It answered one of the requests.
    Taken,
    /// It is a message of its own.
    None,
}

/// Whether `text` answers one of `asked`, which is then answered. Later messages with its `id` are
/// events: some servers put the subscription's on each of them.
fn reply(asked: &mut Vec<Asked>, text: &str) -> Result<Reply, Failure> {
    if asked.is_empty() {
        return Ok(Reply::None);
    }

    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return Ok(Reply::None);
    };
    let error = message.get("error").filter(|error| !error.is_null());

    if error.is_none() && message.get("result").is_none() {
        return Ok(Reply::None);
    }

    let Some(index) = asked
        .iter()
        .position(|asked| message.get("id") == Some(&asked.id))
    else {
        return Ok(Reply::None);
    };
    let answered = asked.remove(index);

    match error {
        None => Ok(Reply::Taken),
        Some(_) if answered.signs_in => Err(Failure::Refused),
        // Its words may hold anything, so only the code is kept.
        Some(error) => Err(Failure::Rejected(error.get("code").and_then(Value::as_i64))),
    }
}

/// Why the server did not switch to WebSocket.
fn refusal(error: Error) -> Failure {
    match error {
        Error::Http(response) => match response.status().as_u16() {
            401 | 403 => Failure::Refused,
            status => Failure::Status {
                status: StatusCode::from_u16(status).unwrap_or_default(),
                retry_after: None,
            },
        },
        _ => Failure::Protocol,
    }
}

fn ended(error: Error) -> Failure {
    match error {
        Error::Capacity(_) => Failure::TooLong,
        _ => Failure::Closed,
    }
}
