//! Serves the apps over iroh as well (see `thingy_proto::http::IROH_ALPN`): an
//! app that knows the server's endpoint id reaches it from any network, with
//! no public address in front. Each stream of a connection carries one
//! HTTP/1.1 request to the same service the TCP listener serves.

use crate::protocol::http::IROH_ALPN;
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
use std::net::Ipv4Addr;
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

/// Serves `service` to the apps that connect to `endpoint`. The router owns
/// every connection's task: `Router::shutdown` ends them and closes the
/// endpoint.
pub fn serve(endpoint: Endpoint, service: axum::Router) -> Router {
    Router::builder(endpoint)
        .accept(IROH_ALPN, AppHttp { service })
        .spawn()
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
