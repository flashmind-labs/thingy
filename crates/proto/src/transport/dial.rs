//! Reaching the server by its iroh endpoint id instead of a URL: the same
//! HTTP requests as `http`, each on its own stream of one iroh connection.
//! Nothing on the way needs a public address, and iroh's relays carry the
//! connection until the two sides find a direct path.

use crate::http::{IROH_ALPN, SERVER_PATH};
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
use std::{
    convert::Infallible,
    fmt, io,
    net::SocketAddr,
    str::FromStr,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, Notify},
    time::{sleep, timeout},
};
use tokio_util::task::AbortOnDropHandle;

/// How long finding the server and connecting to it may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the server has to answer on a held connection before `refresh`
/// takes it for dead.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// How long the endpoint a connection died on has to make another. It knows
/// the way to the server, so it is the fastest, unless it died as well.
const REUSE_TIMEOUT: Duration = Duration::from_secs(1);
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
    /// The endpoint the caller gave, which is never replaced.
    given: Option<Endpoint>,
    /// The endpoint made here, bound when first needed.
    endpoint: AsyncMutex<Option<Endpoint>>,
    /// Held while connecting, so concurrent requests make one connection.
    connection: AsyncMutex<Option<Connection>>,
    /// Starts a dial under way again.
    redial: Notify,
    /// A connection or a dial died, and maybe the endpoint with it.
    suspect: AtomicBool,
}

impl Dial {
    /// Dials `server` from an endpoint of its own, bound by the first
    /// request and signed in to iroh as `key`.
    pub(crate) fn new(server: EndpointAddr, key: SecretKey) -> Self {
        Self {
            server,
            key,
            given: None,
            endpoint: AsyncMutex::new(None),
            connection: AsyncMutex::new(None),
            redial: Notify::new(),
            suspect: AtomicBool::new(false),
        }
    }

    /// Dials `server` from `endpoint`.
    pub(crate) fn from_endpoint(endpoint: Endpoint, server: EndpointAddr) -> Self {
        Self {
            server,
            key: endpoint.secret_key().clone(),
            given: Some(endpoint),
            endpoint: AsyncMutex::new(None),
            connection: AsyncMutex::new(None),
            redial: Notify::new(),
            suspect: AtomicBool::new(false),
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
        let stream = self.open().await?;
        exchange(stream, method, path, headers, payload).await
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
        let connection = loop {
            tokio::select! {
                connected = self.connect(IROH_ALPN) => break connected?,
                () = self.redial.notified() => self.suspect_endpoint().await,
                () = sleep(REUSE_TIMEOUT), if self.suspect.load(Ordering::Relaxed) => {
                    self.drop_endpoint().await;
                }
            }
        };
        self.suspect.store(false, Ordering::Relaxed);
        let stream = connection.open_bi().await?;
        *held = Some(connection);
        Ok(stream)
    }

    /// Drops the held connection when the server no longer answers on it, as
    /// after the system froze the app, so the next request dials at once
    /// instead of waiting for the connection to time out. The endpoint is
    /// replaced too when it cannot connect again soon, since its relay
    /// connection was frozen as well. A dial under way starts again. True when the connection was dropped.
    ///
    /// The endpoint is shared with `connect`, whose connections close as well.
    pub(crate) async fn refresh(&self) -> bool {
        self.redial.notify_waiters();
        let mut held = self.connection.lock().await;

        let Some(connection) = held.as_ref() else {
            return false;
        };

        if answers(connection).await {
            return false;
        }

        // Fails the requests still on it, so they are sent again now.
        connection.close(0u32.into(), b"");
        *held = None;
        self.suspect_endpoint().await;
        true
    }

    /// Gives the endpoint `REUSE_TIMEOUT` to connect before it is replaced.
    async fn suspect_endpoint(&self) {
        self.suspect.store(true, Ordering::Relaxed);

        // Android does not tell iroh that the network is another one now.
        if let Ok(endpoint) = self.endpoint().await {
            endpoint.network_change().await;
        }
    }

    /// Closes the endpoint made here, if any; the next dial binds another.
    async fn drop_endpoint(&self) {
        if let Some(endpoint) = self.endpoint.lock().await.take() {
            tokio::spawn(async move { endpoint.close().await });
        }

        self.suspect.store(false, Ordering::Relaxed);
    }

    async fn endpoint(&self) -> Result<Endpoint> {
        if let Some(given) = &self.given {
            return Ok(given.clone());
        }

        let mut held = self.endpoint.lock().await;

        if let Some(endpoint) = held.as_ref() {
            return Ok(endpoint.clone());
        }

        // Finds servers and uses the relays as `presets::N0` does, but
        // publishes no address of its own: nothing dials an app.
        let endpoint = Endpoint::builder(presets::Minimal)
            .address_lookup(PkarrResolver::n0_dns())
            .address_lookup(DnsAddressLookup::n0_dns())
            .relay_mode(default_relay_mode())
            .secret_key(self.key.clone())
            .bind()
            .await
            .context("could not start iroh")?;
        *held = Some(endpoint.clone());
        Ok(endpoint)
    }
}

/// Sends one request on `stream` and returns the reply as it starts.
async fn exchange(
    stream: (SendStream, RecvStream),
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

    let (send, recv) = stream;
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

/// Whether the server still answers on `connection`.
async fn answers(connection: &Connection) -> bool {
    let probe = async {
        let stream = connection.open_bi().await?;
        exchange(
            stream,
            Method::GET,
            SERVER_PATH,
            HeaderMap::new(),
            Payload::Empty,
        )
        .await
    };

    matches!(timeout(PROBE_TIMEOUT, probe).await, Ok(Ok(_)))
}

fn never(never: Infallible) -> io::Error {
    match never {}
}

#[cfg(test)]
#[path = "../tests/transport_dial.rs"]
mod tests;
