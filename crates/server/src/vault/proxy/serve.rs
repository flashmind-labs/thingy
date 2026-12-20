//! The proxy's connections: `CONNECT` tunnels, read into for hosts a live
//! secret is allowed for, and plain HTTP requests.

use super::{
    Entry, Inner, MAX_BODY,
    swap::{Refusal, Target, scrub, scrub_headers, swap_request},
};
use crate::AsyncMutex;
use bytes::{Bytes, BytesMut};
use futures::{StreamExt, stream};
use http_body_util::{BodyExt, BodyStream, Empty, Full, StreamBody, combinators::BoxBody};
use hyper::{
    Method, Request, Response, StatusCode, Uri,
    body::{Frame, Incoming},
    client::conn::http1::SendRequest,
    header::{self, HeaderName, HeaderValue},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use std::{convert::Infallible, sync::Arc};
use tokio::net::TcpListener;
use tokio_rustls::{TlsAcceptor, TlsConnector};

type Body = BoxBody<Bytes, hyper::Error>;

/// Headers that belong to one hop, never sent on.
const HOP: &[HeaderName] = &[
    header::CONNECTION,
    header::PROXY_AUTHORIZATION,
    header::PROXY_AUTHENTICATE,
    header::TE,
    header::TRAILER,
    header::TRANSFER_ENCODING,
    header::UPGRADE,
];

pub(super) async fn accept(listener: TcpListener, inner: Arc<Inner>) {
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                log::warn!("secrets proxy: accepting: {error}");
                continue;
            }
        };
        let inner = inner.clone();

        tokio::spawn(async move {
            let service = service_fn(move |request| front(request, inner.clone()));
            let served = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades()
                .await;

            if let Err(error) = served {
                log::debug!("secrets proxy: a connection ended: {error}");
            }
        });
    }
}

/// A request to the proxy itself: a `CONNECT`, or a plain HTTP request.
async fn front(
    request: Request<Incoming>,
    inner: Arc<Inner>,
) -> Result<Response<Body>, Infallible> {
    if request.method() == Method::CONNECT {
        return Ok(connect(request, inner));
    }

    let Some(host) = request.uri().host().map(str::to_owned) else {
        return Ok(text(
            StatusCode::BAD_REQUEST,
            "Thingy's proxy takes CONNECT or an absolute http:// URL.",
        ));
    };
    let port = request.uri().port_u16().unwrap_or(80);

    if request.uri().scheme_str() != Some("http") {
        return Ok(text(
            StatusCode::BAD_REQUEST,
            "Thingy's proxy takes http:// URLs.",
        ));
    }

    let target = Target {
        host: &host,
        https: false,
    };
    let upstream = Upstream {
        host: host.clone(),
        port,
        tls: None,
        sender: AsyncMutex::new(None),
    };
    Ok(forward(request, &target, &inner, &upstream).await)
}

/// Answers a `CONNECT`, then reads into the tunnel or passes it through.
fn connect(request: Request<Incoming>, inner: Arc<Inner>) -> Response<Body> {
    let Some(authority) = request.uri().authority().cloned() else {
        return text(StatusCode::BAD_REQUEST, "CONNECT needs host:port.");
    };
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let port = authority.port_u16().unwrap_or(443);

    tokio::spawn(async move {
        let upgraded = match hyper::upgrade::on(request).await {
            Ok(upgraded) => TokioIo::new(upgraded),
            Err(error) => {
                log::debug!("secrets proxy: CONNECT to {host} not upgraded: {error}");
                return;
            }
        };

        let ended = match inner.reads() {
            true => read_into(upgraded, host.clone(), port, inner).await,
            false => pass_through(upgraded, &host, port, &inner).await,
        };

        if let Err(error) = ended {
            log::debug!("secrets proxy: tunnel to {host} ended: {error:#}");
        }
    });

    Response::new(empty())
}

/// Copies the tunnel to `host` unread.
async fn pass_through(
    mut client: TokioIo<hyper::upgrade::Upgraded>,
    host: &str,
    port: u16,
    inner: &Inner,
) -> anyhow::Result<()> {
    let mut server = inner.open(host, port).await?;
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

/// Answers TLS as `host` and serves the requests inside the tunnel.
async fn read_into(
    client: TokioIo<hyper::upgrade::Upgraded>,
    host: String,
    port: u16,
    inner: Arc<Inner>,
) -> anyhow::Result<()> {
    let acceptor = TlsAcceptor::from(inner.ca.server_config(&host)?);
    let tls = acceptor.accept(client).await?;
    let upstream = Arc::new(Upstream {
        host: host.clone(),
        port,
        tls: Some(TlsConnector::from(inner.upstream.clone())),
        sender: AsyncMutex::new(None),
    });

    let service = service_fn(move |request| {
        let inner = inner.clone();
        let upstream = upstream.clone();

        async move {
            let target = Target {
                host: &upstream.host,
                https: true,
            };
            Ok::<_, Infallible>(forward(request, &target, &inner, &upstream).await)
        }
    });
    hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(tls), service)
        .await?;
    Ok(())
}

/// One server the proxy sends a client's requests on to, over one connection.
struct Upstream {
    host: String,
    port: u16,
    /// TLS to the server, with the usual certificate checks; `None` for plain HTTP.
    tls: Option<TlsConnector>,
    sender: AsyncMutex<Option<SendRequest<Body>>>,
}

impl Upstream {
    async fn send(
        &self,
        request: Request<Body>,
        inner: &Inner,
    ) -> anyhow::Result<Response<Incoming>> {
        let mut sender = self.sender.lock().await;

        if sender.as_ref().is_none_or(SendRequest::is_closed) {
            *sender = Some(self.connect(inner).await?);
        }

        let Some(open) = sender.as_mut() else {
            anyhow::bail!("no connection to {}", self.host);
        };
        open.ready().await?;
        Ok(open.send_request(request).await?)
    }

    async fn connect(&self, inner: &Inner) -> anyhow::Result<SendRequest<Body>> {
        let tcp = inner.open(&self.host, self.port).await?;

        let sender = match &self.tls {
            Some(tls) => {
                let name = ServerName::try_from(self.host.clone())?;
                let stream = tls.connect(name, tcp).await?;
                let (sender, connection) =
                    hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
                tokio::spawn(connection);
                sender
            }
            None => {
                let (sender, connection) =
                    hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await?;
                tokio::spawn(connection);
                sender
            }
        };

        Ok(sender)
    }
}

/// Swaps the request's placeholders, sends it on and scrubs the response.
async fn forward(
    request: Request<Incoming>,
    target: &Target<'_>,
    inner: &Inner,
    upstream: &Upstream,
) -> Response<Body> {
    let (mut parts, body) = request.into_parts();
    let entries = inner.entries();

    let (body, whole) = match read_capped(body).await {
        Ok(Read::Whole(bytes)) => (Vec::from(bytes), true),
        Ok(Read::Over(prefix, rest)) => {
            let passed = Request::from_parts(parts, chain(prefix, rest));
            return send_on(passed, &[], inner, upstream, target).await;
        }
        Err(error) => {
            return text(
                StatusCode::BAD_REQUEST,
                &format!("Reading the request failed: {error}"),
            );
        }
    };
    let mut body = body;

    let swapped = match swap_request(&mut parts, &mut body, target, &entries) {
        Ok(swapped) => swapped,
        Err(refusal) => return refuse(&refusal),
    };

    for name in HOP {
        parts.headers.remove(name);
    }
    parts.headers.remove("proxy-connection");
    parts.headers.remove("keep-alive");

    if !swapped.is_empty() {
        // An encoded response could hide a value from the scrub.
        parts.headers.remove(header::ACCEPT_ENCODING);
        log::info!(
            "secrets proxy: sent {} to {}",
            swapped
                .iter()
                .map(|e| e.name.as_ref())
                .collect::<Vec<_>>()
                .join(", "),
            target.host
        );
    }

    if whole && (!body.is_empty() || parts.headers.contains_key(header::CONTENT_LENGTH)) {
        parts
            .headers
            .insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
    }

    // Origin form for the server: the path and query alone.
    if let Some(path) = parts.uri.path_and_query().cloned() {
        parts.uri = Uri::from(path);
    }

    let scrubbed: Vec<Arc<Entry>> = entries
        .into_iter()
        .filter(|entry| entry.allows(target.host))
        .collect();
    let request = Request::from_parts(parts, full(body));
    send_on(request, &scrubbed, inner, upstream, target).await
}

/// Sends `request` to the server and returns its response, with the values
/// of `entries` put back as placeholders.
async fn send_on(
    request: Request<Body>,
    entries: &[Arc<Entry>],
    inner: &Inner,
    upstream: &Upstream,
    target: &Target<'_>,
) -> Response<Body> {
    let response = match upstream.send(request, inner).await {
        Ok(response) => response,
        Err(error) => {
            log::info!("secrets proxy: reaching {} failed: {error:#}", target.host);
            return text(
                StatusCode::BAD_GATEWAY,
                &format!("Thingy's proxy could not reach {}: {error}", target.host),
            );
        }
    };
    let (mut parts, body) = response.into_parts();

    if entries.is_empty() {
        return Response::from_parts(parts, body.boxed());
    }

    scrub_headers(&mut parts.headers, entries);

    match read_capped(body).await {
        Ok(Read::Whole(bytes)) => {
            let bytes = match scrub(&bytes, entries) {
                Some(scrubbed) => Bytes::from(scrubbed),
                None => bytes,
            };
            parts.headers.remove(header::TRANSFER_ENCODING);
            parts
                .headers
                .insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
            Response::from_parts(parts, full(bytes))
        }
        Ok(Read::Over(prefix, rest)) => Response::from_parts(parts, chain(prefix, rest)),
        Err(error) => text(
            StatusCode::BAD_GATEWAY,
            &format!("Reading {}'s answer failed: {error}", target.host),
        ),
    }
}

enum Read {
    Whole(Bytes),
    /// More than [`MAX_BODY`]: what was read, and the rest.
    Over(Bytes, Incoming),
}

/// Reads `body` whole, up to [`MAX_BODY`]. Trailers are dropped.
async fn read_capped(mut body: Incoming) -> Result<Read, hyper::Error> {
    let mut read = BytesMut::new();

    while let Some(frame) = body.frame().await {
        if let Ok(data) = frame?.into_data() {
            read.extend_from_slice(&data);
        }

        if read.len() > MAX_BODY {
            return Ok(Read::Over(read.freeze(), body));
        }
    }

    Ok(Read::Whole(read.freeze()))
}

/// What was read of a body, then the rest of it.
fn chain(prefix: Bytes, rest: Incoming) -> Body {
    let first = stream::once(async move { Ok(Frame::data(prefix)) });
    BodyExt::boxed(StreamBody::new(first.chain(BodyStream::new(rest))))
}

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

fn empty() -> Body {
    Empty::new().map_err(|never| match never {}).boxed()
}

fn text(status: StatusCode, message: &str) -> Response<Body> {
    let mut response = Response::new(full(format!("{message}\n")));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn refuse(refusal: &Refusal) -> Response<Body> {
    log::info!("secrets proxy: {refusal}");
    let mut response = text(StatusCode::FORBIDDEN, &refusal.to_string());
    response.headers_mut().insert(
        HeaderName::from_static("x-thingy-proxy"),
        HeaderValue::from_static("refused"),
    );
    response
}
