//! Reaching the server by its iroh endpoint id instead of a URL: the same
//! HTTP requests as `http`, each on its own stream of one iroh connection.
//! Nothing on the way needs a public address, and iroh's relays carry the
//! connection until the two sides find a direct path.

use crate::http::IROH_ALPN;
use anyhow::{Context, Result};
use bytes::Bytes;
use futures::{FutureExt, StreamExt, TryStreamExt, future::BoxFuture, stream::BoxStream};
use http_body_util::{BodyExt, Empty, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::{
    HeaderMap, Method, Request, Response,
    body::{Frame, Incoming},
    client::conn::http1,
    header::{HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey,
    address_lookup::{DnsAddressLookup, PkarrResolver},
    endpoint::{Connection, RecvStream, SendStream, default_relay_mode, presets},
};
use std::{convert::Infallible, fmt, io, net::SocketAddr, str::FromStr, time::Duration};
use tokio::{
    sync::{Mutex as AsyncMutex, OnceCell},
    time::timeout,
};
use tokio_util::task::AbortOnDropHandle;

/// How long finding the server and connecting to it may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// What starts an address that names an endpoint: `iroh:<endpoint id>`.
const IROH_PREFIX: &str = "iroh:";
/// The `Host` of a request on an iroh stream, where no host is asked for.
const HOST_NAME: &str = "thingy";

/// Where a server answers: a URL, or its iroh endpoint.
///
/// As text it is `https://example.com`, `http://127.0.0.1:47122` or
/// `iroh:<endpoint id>`. The last may name addresses to try first, for a
/// server with no relay to find it through: `iroh:<endpoint id>@192.0.2.1:4433`,
/// more of them split by commas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerAddress {
    /// The URL without a trailing slash.
    Http(String),
    Iroh(EndpointAddr),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("the server address must start with https://, http:// or iroh:")]
    Scheme,
    #[error("the server's endpoint id is not valid")]
    EndpointId,
    #[error("{0} is not an address such as 192.0.2.1:4433")]
    Direct(String),
}

impl FromStr for ServerAddress {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();

        let Some(endpoint) = text.strip_prefix(IROH_PREFIX) else {
            if !text.starts_with("https://") && !text.starts_with("http://") {
                return Err(AddressError::Scheme);
            }

            return Ok(Self::Http(text.trim_end_matches('/').to_owned()));
        };
        let (id, direct) = match endpoint.split_once('@') {
            Some((id, direct)) => (id, Some(direct)),
            None => (endpoint, None),
        };
        let id = id
            .parse::<EndpointId>()
            .map_err(|_| AddressError::EndpointId)?;
        let mut addr = EndpointAddr::new(id);

        for direct in direct.into_iter().flat_map(|all| all.split(',')) {
            let direct = direct
                .trim()
                .parse::<SocketAddr>()
                .map_err(|_| AddressError::Direct(direct.to_owned()))?;
            addr = addr.with_ip_addr(direct);
        }

        Ok(Self::Iroh(addr))
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(url) => f.write_str(url),
            Self::Iroh(addr) => {
                write!(f, "{IROH_PREFIX}{}", addr.id)?;

                for (at, direct) in addr.ip_addrs().enumerate() {
                    write!(f, "{}{direct}", if at == 0 { '@' } else { ',' })?;
                }

                Ok(())
            }
        }
    }
}

/// What a request carries up.
pub(crate) enum Payload {
    Empty,
    Whole(Bytes),
    /// Sent as it comes, for a `Duplex`.
    Stream(BoxStream<'static, io::Result<Bytes>>),
}

/// What came back, from either way of reaching the server.
pub(crate) struct Reply {
    pub(crate) status: hyper::StatusCode,
    pub(crate) headers: HeaderMap,
    pub(crate) body: BoxStream<'static, io::Result<Bytes>>,
}

/// The server's endpoint and the one connection to it, which every request
/// shares. A connection that dropped is made again by the next request.
pub(crate) struct Dial {
    server: EndpointAddr,
    key: SecretKey,
    endpoint: OnceCell<Endpoint>,
    /// Held while connecting, so concurrent requests make one connection.
    connection: AsyncMutex<Option<Connection>>,
}

impl Dial {
    /// Dials `server` from an endpoint of its own, bound by the first
    /// request and signed in to iroh as `key`.
    pub(crate) fn new(server: EndpointAddr, key: SecretKey) -> Self {
        Self {
            server,
            key,
            endpoint: OnceCell::new(),
            connection: AsyncMutex::new(None),
        }
    }

    /// Dials `server` from `endpoint`.
    pub(crate) fn from_endpoint(endpoint: Endpoint, server: EndpointAddr) -> Self {
        Self {
            server,
            key: endpoint.secret_key().clone(),
            endpoint: OnceCell::new_with(Some(endpoint)),
            connection: AsyncMutex::new(None),
        }
    }

    /// Sends one request on a stream of its own and returns the reply as it
    /// starts. The stream closes when the reply's body ends or is dropped.
    ///
    /// Boxed, so a caller's future does not carry iroh's types: proving one
    /// `Send` through them runs past the compiler's recursion limit.
    pub(crate) fn send<'a>(
        &'a self,
        method: Method,
        path: &'a str,
        headers: HeaderMap,
        payload: Payload,
    ) -> BoxFuture<'a, Result<Reply>> {
        self.request(method, path, headers, payload).boxed()
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        headers: HeaderMap,
        payload: Payload,
    ) -> Result<Reply> {
        let body: UnsyncBoxBody<Bytes, io::Error> = match payload {
            Payload::Empty => Empty::new().map_err(never).boxed_unsync(),
            Payload::Whole(bytes) => Full::new(bytes).map_err(never).boxed_unsync(),
            Payload::Stream(stream) => StreamBody::new(stream.map_ok(Frame::data)).boxed_unsync(),
        };
        let mut request = Request::builder().method(method).uri(path).body(body)?;
        *request.headers_mut() = headers;
        request
            .headers_mut()
            .insert(HOST, HeaderValue::from_static(HOST_NAME));

        let (send, recv) = self.open().await?;
        let io = TokioIo::new(tokio::io::join(recv, send));
        let (mut sender, connection) = http1::handshake(io).await?;
        // Moves the request up and the reply down until the reply's body,
        // which holds it, is dropped.
        let driver = AbortOnDropHandle::new(tokio::spawn(async move {
            if let Err(e) = connection.await {
                log::debug!("a request's stream ended badly: {e}");
            }
        }));
        let response: Response<Incoming> = sender.send_request(request).await?;

        let (parts, incoming) = response.into_parts();
        let body = incoming
            .into_data_stream()
            .map(move |chunk| {
                let _held = &driver;
                chunk.map_err(io::Error::other)
            })
            .boxed();
        Ok(Reply {
            status: parts.status,
            headers: parts.headers,
            body,
        })
    }

    /// A connection of its own to the server on `alpn`, from the same
    /// endpoint and key as the requests: for a link beside HTTP, such as
    /// `desktop::DESKTOP_ALPN`. The requests' connection is left alone.
    pub(crate) async fn connect(&self, alpn: &[u8]) -> Result<Connection> {
        let endpoint = self.endpoint().await?;
        timeout(CONNECT_TIMEOUT, endpoint.connect(self.server.clone(), alpn))
            .await
            .context("connecting to the server timed out")?
            .context("could not connect to the server")
    }

    /// A new stream, on a new connection when the one held has closed.
    async fn open(&self) -> Result<(SendStream, RecvStream)> {
        let mut held = self.connection.lock().await;

        if let Some(connection) = held.as_ref().filter(|c| c.close_reason().is_none()) {
            match connection.open_bi().await {
                Ok(stream) => return Ok(stream),
                Err(e) => log::debug!("the server's connection closed: {e}"),
            }
        }

        *held = None;
        let endpoint = self.endpoint().await?;
        let connection = timeout(
            CONNECT_TIMEOUT,
            endpoint.connect(self.server.clone(), IROH_ALPN),
        )
        .await
        .context("connecting to the server timed out")?
        .context("could not connect to the server")?;
        let stream = connection.open_bi().await?;
        *held = Some(connection);
        Ok(stream)
    }

    async fn endpoint(&self) -> Result<&Endpoint> {
        self.endpoint
            .get_or_try_init(|| async {
                // Finds servers and uses the relays as `presets::N0` does, but
                // publishes no address of its own: nothing dials an app.
                Endpoint::builder(presets::Minimal)
                    .address_lookup(PkarrResolver::n0_dns())
                    .address_lookup(DnsAddressLookup::n0_dns())
                    .relay_mode(default_relay_mode())
                    .secret_key(self.key.clone())
                    .bind()
                    .await
                    .context("could not start iroh")
            })
            .await
    }
}

fn never(never: Infallible) -> io::Error {
    match never {}
}

#[cfg(test)]
#[path = "../tests/transport_dial.rs"]
mod tests;
