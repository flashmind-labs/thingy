//! Thingy's proxy for commands that use secrets: one HTTP proxy on the
//! server's loopback for every command.
//!
//! A command run with secrets gets each as a [`Placeholder`] in its
//! environment, `HTTPS_PROXY` pointing here and a CA bundle that trusts the
//! proxy's own CA. For `CONNECT` to a host a live secret is allowed for, the
//! proxy answers TLS itself with a certificate its CA issues, reads the
//! request, swaps each placeholder (in headers, a `Basic` authorization, the
//! path and query, and the body) for the value, and sends it on over TLS
//! with the usual certificate checks. Values in the response go back to
//! their placeholders. A request that carries a placeholder to a host its
//! secret is not allowed for, or over plain HTTP, is refused.
//!
//! While any placeholder is live the proxy reads every tunnel, so it sees a
//! placeholder going anywhere; with none live it tunnels unread. A tunnel
//! it reads must carry HTTP/1.1: websockets and other protocols over
//! `CONNECT` fail while a command uses secrets. A placeholder lives as long as its [`Lease`], the command's run: anything
//! the command leaves running gets refused values afterwards. Bodies are
//! read whole up to [`MAX_BODY`]; a larger one passes as it is, unswapped.

mod ca;
mod serve;
mod swap;

use super::{HostPattern, Placeholder, SecretName};
use anyhow::{Context, Result};
use ca::Ca;
use rustls::{ClientConfig, RootCertStore, crypto::CryptoProvider, pki_types::CertificateDer};
use secrecy::SecretString;
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;

/// The most of a body the proxy reads to swap or scrub.
const MAX_BODY: usize = 8 * 1024 * 1024;
/// Debian's bundle of the CAs every command trusts.
pub const SYSTEM_BUNDLE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// Where the proxy keeps its files and whom it trusts upstream.
pub struct ProxyConfig {
    /// Where it writes its CA and the bundle commands trust.
    pub dir: PathBuf,
    /// The bundle of public CAs it adds its own to, when there is one.
    pub system_bundle: Option<PathBuf>,
    /// CAs it trusts upstream besides the system's, for tests.
    pub extra_roots: Vec<CertificateDer<'static>>,
    /// Addresses to reach hosts at instead of looking them up, for tests.
    pub pins: Vec<(String, SocketAddr)>,
}

/// A secret a command may use.
pub struct Grant {
    pub name: SecretName,
    pub value: SecretString,
    pub hosts: Vec<HostPattern>,
}

/// A live placeholder and the secret it stands for.
struct Entry {
    name: SecretName,
    value: SecretString,
    hosts: Vec<HostPattern>,
    placeholder: Placeholder,
}

impl Entry {
    fn allows(&self, host: &str) -> bool {
        self.hosts.iter().any(|pattern| pattern.matches(host))
    }
}

struct Inner {
    ca: Ca,
    upstream: Arc<ClientConfig>,
    /// Live entries by placeholder.
    entries: Mutex<HashMap<Placeholder, Arc<Entry>>>,
    pins: Vec<(String, SocketAddr)>,
}

impl Inner {
    fn entries(&self) -> Vec<Arc<Entry>> {
        crate::lock(&self.entries).values().cloned().collect()
    }

    /// Whether any placeholder is live, so the proxy reads tunnels.
    fn reads(&self) -> bool {
        !crate::lock(&self.entries).is_empty()
    }

    /// Where to reach `host` on `port`.
    async fn open(&self, host: &str, port: u16) -> std::io::Result<tokio::net::TcpStream> {
        match self.pins.iter().find(|(pinned, _)| pinned == host) {
            Some((_, addr)) => tokio::net::TcpStream::connect(addr).await,
            None => tokio::net::TcpStream::connect((host, port)).await,
        }
    }
}

/// The proxy, running until the server stops.
#[derive(Clone)]
pub struct Proxy {
    inner: Arc<Inner>,
    addr: SocketAddr,
    /// Public CAs and the proxy's.
    bundle: PathBuf,
    /// The proxy's CA alone.
    ca_file: PathBuf,
}

impl Proxy {
    /// Starts the proxy on a free loopback port and writes its CA files.
    pub async fn start(config: ProxyConfig) -> Result<Self> {
        let ca = Ca::new()?;
        let (bundle, ca_file) = write_bundle(&config, ca.pem())?;

        let mut roots = RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        for error in &native.errors {
            log::warn!("secrets proxy: reading the system's CAs: {error}");
        }
        let (added, _) = roots.add_parsable_certificates(native.certs);
        for root in config.extra_roots {
            roots.add(root).context("an extra CA for the proxy")?;
        }
        log::info!("secrets proxy: trusting {added} system CAs upstream");

        let mut upstream = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .context("the proxy's TLS versions")?
            .with_root_certificates(roots)
            .with_no_client_auth();
        upstream.alpn_protocols = vec![b"http/1.1".to_vec()];

        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("starting the secrets proxy")?;
        let addr = listener.local_addr()?;
        let inner = Arc::new(Inner {
            ca,
            upstream: Arc::new(upstream),
            entries: Default::default(),
            pins: config.pins,
        });

        tokio::spawn(serve::accept(listener, inner.clone()));
        log::info!("secrets proxy: listening on {addr}");

        Ok(Self {
            inner,
            addr,
            bundle,
            ca_file,
        })
    }

    /// Placeholders for `grants`, live until the lease is dropped.
    pub fn lease(&self, grants: Vec<Grant>) -> Lease {
        let mut entries = crate::lock(&self.inner.entries);
        let mut env = Vec::new();
        let mut placeholders = Vec::new();

        for Grant { name, value, hosts } in grants {
            let placeholder = Placeholder::new(&name);
            env.push((name.to_string(), placeholder.as_ref().to_owned()));
            placeholders.push(placeholder.clone());
            entries.insert(
                placeholder.clone(),
                Arc::new(Entry {
                    name,
                    value,
                    hosts,
                    placeholder,
                }),
            );
        }

        let proxy = format!("http://{}", self.addr);
        for var in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
            env.push((var.to_owned(), proxy.clone()));
        }
        let bundle = self.bundle.display().to_string();
        for var in [
            "SSL_CERT_FILE",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
            "GIT_SSL_CAINFO",
        ] {
            env.push((var.to_owned(), bundle.clone()));
        }
        env.push((
            "NODE_EXTRA_CA_CERTS".to_owned(),
            self.ca_file.display().to_string(),
        ));

        Lease {
            inner: self.inner.clone(),
            placeholders,
            env,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The bundle of CAs commands trust: the system's and the proxy's.
    pub fn bundle(&self) -> &Path {
        &self.bundle
    }
}

/// A command's placeholders, live until it is dropped.
pub struct Lease {
    inner: Arc<Inner>,
    placeholders: Vec<Placeholder>,
    env: Vec<(String, String)>,
}

impl Lease {
    /// What the command's environment gets: each secret's placeholder, the
    /// proxy and the CA bundle.
    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut entries = crate::lock(&self.inner.entries);

        for placeholder in &self.placeholders {
            entries.remove(placeholder);
        }
    }
}

/// The crypto the proxy's TLS uses, whatever the process installed.
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Writes the proxy's CA and the bundle commands trust into `config.dir`.
fn write_bundle(config: &ProxyConfig, ca: &str) -> Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(&config.dir)
        .with_context(|| format!("making {}", config.dir.display()))?;

    let system = match &config.system_bundle {
        Some(path) => std::fs::read_to_string(path).unwrap_or_else(|error| {
            log::warn!("secrets proxy: reading {}: {error}", path.display());
            String::new()
        }),
        None => String::new(),
    };
    let ca_file = config.dir.join("thingy-ca.pem");
    let bundle = config.dir.join("ca-bundle.pem");

    std::fs::write(&ca_file, ca).context("writing the proxy's CA")?;
    std::fs::write(&bundle, format!("{}\n{ca}", system.trim_end()))
        .context("writing the proxy's CA bundle")?;
    Ok((bundle, ca_file))
}

#[cfg(test)]
#[path = "../../tests/vault_proxy.rs"]
mod tests;
