//! The one way a listener reaches out: TLS to a public address, whichever protocol goes over it.

use super::adapter::Failure;
use crate::{account::credentials::net, tools::fetch};
use anyhow::{Context, Result};
use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use rustls::{
    ClientConfig,
    pki_types::{CertificateDer, ServerName},
};
use std::{io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::net::{TcpStream, lookup_host};
use tokio_rustls::{TlsConnector, client::TlsStream};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(super) struct Network {
    tls: ClientConfig,
    hosts: Hosts,
}

impl Network {
    /// Trusts `extra_roots` besides the public CAs, and reaches the hosts in `pins` at their
    /// address instead of looking them up; both are for tests.
    pub(super) fn new(
        extra_roots: Vec<CertificateDer<'static>>,
        pins: Vec<(String, SocketAddr)>,
    ) -> Result<Self> {
        let mut roots = thingy_proto::https::public_roots();

        for root in extra_roots {
            roots.add(root).context("an extra CA for the listeners")?;
        }

        Ok(Self {
            tls: thingy_proto::https::tls_config(roots),
            hosts: Hosts(Arc::new(pins)),
        })
    }

    /// An HTTP client that follows no redirect, since one could take a secret to another host,
    /// and gives up on a response that says nothing for `idle`.
    pub(super) fn http(&self, idle: Duration) -> Result<reqwest::Client, Failure> {
        reqwest::Client::builder()
            .tls_backend_preconfigured(self.tls.clone())
            .dns_resolver(self.hosts.clone())
            .no_proxy()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(idle)
            .user_agent("Thingy")
            .build()
            .map_err(|_| Failure::Unreachable)
    }

    /// A TLS connection to `host`, for the protocols that are not HTTP requests.
    pub(super) async fn connect(
        &self,
        host: &str,
        port: u16,
    ) -> Result<TlsStream<TcpStream>, Failure> {
        let addrs = self
            .hosts
            .find(host, port)
            .await
            .map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => Failure::NotPublic,
                _ => Failure::Unreachable,
            })?;
        let name = ServerName::try_from(host.to_owned()).map_err(|_| Failure::Unreachable)?;
        let connector = TlsConnector::from(Arc::new(self.tls.clone()));
        let connecting = async {
            let tcp = TcpStream::connect(addrs.as_slice()).await?;
            connector.connect(name, tcp).await
        };

        tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| Failure::Silent)?
            .map_err(|_| Failure::Unreachable)
    }
}

/// Looks hosts up and keeps their public addresses alone.
#[derive(Clone)]
struct Hosts(Arc<Vec<(String, SocketAddr)>>);

impl Hosts {
    async fn find(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if let Some((_, addr)) = self.0.iter().find(|(pinned, _)| pinned == host) {
            return Ok(vec![*addr]);
        }

        let public: Vec<SocketAddr> = lookup_host((host, port))
            .await?
            // Each check knows ranges the other does not, such as a mesh network's.
            .filter(|addr| net::is_public(addr.ip()) && fetch::is_public(addr.ip()))
            .collect();

        match public.is_empty() {
            true => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the host has no public address",
            )),
            false => Ok(public),
        }
    }
}

impl Resolve for Hosts {
    fn resolve(&self, name: Name) -> Resolving {
        let hosts = self.clone();

        Box::pin(async move {
            let found = hosts.find(name.as_str(), 0).await?;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}
