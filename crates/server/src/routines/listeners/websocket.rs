//! WebSocket streams over the listeners' own connection, so their address is checked.

use super::{
    WebSocketSource,
    adapter::{Adapter, Dial, Failure, MAX_MESSAGE, Messages},
    http::sign,
};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use reqwest::StatusCode;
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

        if let Some(subscribe) = &self.0.subscribe {
            socket
                .send(Frame::text(subscribe.clone()))
                .await
                .map_err(|_| Failure::Closed)?;
        }

        let idle = dial.idle;
        Ok(async_stream::try_stream! {
            // A quiet server is asked once whether it is still there.
            let mut asked = false;

            loop {
                let frame = match timeout(idle / 2, socket.next()).await {
                    Ok(Some(frame)) => frame.map_err(ended)?,
                    Ok(None) => Err(Failure::Closed)?,
                    Err(_) if asked => Err(Failure::Silent)?,
                    Err(_) => {
                        asked = true;
                        socket
                            .send(Frame::Ping(Default::default()))
                            .await
                            .map_err(|_| Failure::Closed)?;
                        continue;
                    }
                };
                asked = false;

                match frame {
                    Frame::Text(text) => yield text.to_string(),
                    Frame::Close(_) => Err(Failure::Closed)?,
                    // tungstenite answers pings itself.
                    _ => {}
                }
            }
        }
        .boxed())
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
