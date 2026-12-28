//! Serves the apps over iroh as well (see `thingy_proto::http::IROH_ALPN`): an
//! app that knows the server's endpoint id reaches it from any network, with
//! no public address in front. Each stream of a connection carries one
//! HTTP/1.1 request to the same service the TCP listener serves.
//!
//! The desktop app on a Mac also dials in with `DESKTOP_ALPN` and stays
//! connected, so the assistant can use that Mac (see `crate::app::desktop`).
//!
//! Another person's server dials in with `SHARE_ALPN` to ask for a shared chat
//! (see `crate::app::shares`). That protocol reaches nothing else, and its key
//! is never an account's.

use crate::{
    app::{App, shares::ShareExchange},
    protocol::{SHARE_ALPN, desktop::DESKTOP_ALPN, http::IROH_ALPN},
};
use anyhow::{Context, Result};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, presets},
    protocol::{AcceptError, ProtocolHandler, Router},
};
use std::{fmt, net::Ipv4Addr, sync::Arc};
use tokio::task::JoinSet;

/// The server's endpoint as apps anywhere find it: its addresses are
/// published under `key`'s endpoint id and iroh's relays carry what cannot
/// go direct. It binds UDP `port`, or a free one. Binding reaches nothing, so
/// a server without a network still starts.
pub async fn bind(key: SecretKey, port: Option<u16>) -> Result<Endpoint> {
    let mut builder = Endpoint::builder(presets::N0).secret_key(key);

    if let Some(port) = port {
        builder = builder
            .bind_addr((Ipv4Addr::UNSPECIFIED, port))
            .with_context(|| format!("iroh cannot bind port {port}"))?;
    }

    builder.bind().await.context("could not start iroh")
}

/// An endpoint on this machine only, with no relays and nothing published:
/// a client needs its address (`Endpoint::addr`). It binds UDP `port`, or a
/// free one for 0. For tests and tools.
pub async fn bind_local(key: SecretKey, port: u16) -> Result<Endpoint> {
    Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .clear_ip_transports()
        .bind_addr((Ipv4Addr::LOCALHOST, port))?
        .bind()
        .await
        .context("could not start iroh")
}

/// Serves `service` to the apps that connect to `endpoint`, links the Macs that
/// dial in for `app`, and turns sharing on when the config lets it. The router
/// owns every connection's task: `Router::shutdown` ends them and closes the
/// endpoint.
pub fn serve(endpoint: Endpoint, service: axum::Router, app: Arc<App>) -> Router {
    let exchange = app.shares().start(endpoint.clone());
    let mut router = Router::builder(endpoint)
        .accept(IROH_ALPN, AppHttp { service })
        .accept(DESKTOP_ALPN, DesktopLink { app });

    if let Some(exchange) = exchange {
        router = router.accept(SHARE_ALPN, ShareLink { exchange });
    }

    router.spawn()
}

/// Another server that asks for a share. The router drops this when it shuts
/// down, which ends sharing and its tasks.
#[derive(Debug)]
struct ShareLink {
    exchange: ShareExchange,
}

impl ProtocolHandler for ShareLink {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        self.exchange.answer(connection).await;
        Ok(())
    }

    async fn shutdown(&self) {
        self.exchange.stop();
    }
}

/// A Mac's desktop app, connected for as long as it stays open.
#[derive(Clone)]
struct DesktopLink {
    app: Arc<App>,
}

impl fmt::Debug for DesktopLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DesktopLink")
    }
}

impl ProtocolHandler for DesktopLink {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        if let Err(e) = self.app.link_desktop(connection).await {
            log::warn!("a desktop link failed: {e:#}");
        }

        Ok(())
    }
}

/// One app's connection: a request per stream.
#[derive(Debug, Clone)]
struct AppHttp {
    service: axum::Router,
}

impl ProtocolHandler for AppHttp {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        // Dropped with the connection, which ends the requests still open.
        let mut requests = JoinSet::new();

        loop {
            tokio::select! {
                stream = connection.accept_bi() => {
                    let Ok((send, recv)) = stream else {
                        break;
                    };
                    requests.spawn(answer(self.service.clone(), send, recv));
                }
                Some(ended) = requests.join_next() => {
                    if let Err(e) = ended && e.is_panic() {
                        log::warn!("a request over iroh panicked: {e}");
                    }
                }
            }
        }

        Ok(())
    }
}

/// Reads the request on a stream and writes its reply, then closes it.
async fn answer(service: axum::Router, send: SendStream, recv: RecvStream) {
    let io = TokioIo::new(tokio::io::join(recv, send));
    let served = http1::Builder::new()
        .timer(TokioTimer::new())
        .keep_alive(false)
        .serve_connection(io, TowerToHyperService::new(service))
        .await;

    if let Err(e) = served {
        log::debug!("a request over iroh ended badly: {e}");
    }
}
