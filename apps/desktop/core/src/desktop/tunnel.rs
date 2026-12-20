//! A command that uses the user's secrets, for `Request::RunWithSecrets`.
//! The real values stay on the server: the command gets placeholders, and
//! its web traffic goes to a listener on this Mac's loopback, which carries
//! each connection to the server's secrets proxy on a stream of its own on
//! the desktop link. The proxy swaps placeholders for values on the hosts
//! the user allowed, answering TLS with its own CA, which the command trusts
//! through files written for it here. The listener and the files go once
//! the command ends.

use super::shell;
use iroh::endpoint::Connection;
use std::{
    future::Future,
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
use thingy_proto::desktop::{
    CA_BUNDLE_VARS, MacStream, NODE_CA_VAR, PROXY_VARS, Reply, SecretsProxy, TunnelKey, write_frame,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};

/// The bundle of public CAs macOS ships, which the command keeps trusting.
const SYSTEM_BUNDLE: &str = "/etc/ssl/cert.pem";

/// One stream to the server's proxy.
pub(super) trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

/// Opens a stream to the server's proxy for one of the command's connections.
pub(super) type Opener = Arc<
    dyn Fn() -> Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>> + Send + Sync,
>;

/// Runs `command` with `secrets`, its connections carried by `open`.
pub(super) async fn run(
    command: &str,
    cwd: Option<&Path>,
    timeout_secs: u64,
    secrets: &SecretsProxy,
    open: Opener,
) -> Reply {
    let listener = match Listener::start(open).await {
        Ok(listener) => listener,
        Err(e) => return failed(format!("The secrets proxy could not start here: {e}")),
    };
    let files = match CaFiles::write(&secrets.ca_pem, Path::new(SYSTEM_BUNDLE)) {
        Ok(files) => files,
        Err(e) => return failed(format!("The secrets proxy's CA could not be saved: {e}")),
    };
    let env = env(secrets, listener.addr, &files);

    shell::run_env(command, cwd, timeout_secs, &env).await
}

/// Opens streams on the desktop link `connection`, each starting with
/// `MacStream::Tunnel` naming `key`.
pub(super) fn opener(connection: Connection, key: TunnelKey) -> Opener {
    Arc::new(move || {
        let connection = connection.clone();
        let key = key.clone();

        Box::pin(async move {
            let (mut send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
            write_frame(&mut send, &MacStream::Tunnel { key }).await?;
            Ok(Box::new(tokio::io::join(recv, send)) as Box<dyn Duplex>)
        })
    })
}

/// The command's environment: each placeholder by name, the listener as
/// its proxy and the CA files.
pub(super) fn env(
    secrets: &SecretsProxy,
    proxy: SocketAddr,
    files: &CaFiles,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = secrets
        .placeholders
        .iter()
        .map(|(name, placeholder)| (name.clone(), placeholder.clone()))
        .collect();
    let proxy = format!("http://{proxy}");
    let bundle = files.bundle.display().to_string();

    env.extend(
        PROXY_VARS
            .iter()
            .map(|var| ((*var).to_owned(), proxy.clone())),
    );
    env.extend(
        CA_BUNDLE_VARS
            .iter()
            .map(|var| ((*var).to_owned(), bundle.clone())),
    );
    env.push((NODE_CA_VAR.to_owned(), files.ca.display().to_string()));
    env
}

/// A listener on the loopback that carries each connection to the proxy,
/// until it is dropped.
pub(super) struct Listener {
    pub(super) addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Listener {
    pub(super) async fn start(open: Opener) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let task = tokio::spawn(carry(listener, open));

        Ok(Self { addr, task })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Takes each connection and carries it on a stream `open` gives. Dropped
/// with the listener's task, the connections still open end with it.
async fn carry(listener: TcpListener, open: Opener) {
    let mut carried = JoinSet::new();

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let mut local = match accepted {
                    Ok((local, _)) => local,
                    Err(e) => {
                        log::debug!("secrets tunnel: accepting: {e}");
                        continue;
                    }
                };
                let open = open.clone();

                carried.spawn(async move {
                    let mut remote = match open().await {
                        Ok(remote) => remote,
                        Err(e) => {
                            log::info!("secrets tunnel: reaching the server: {e}");
                            return;
                        }
                    };

                    if let Err(e) = tokio::io::copy_bidirectional(&mut local, &mut remote).await {
                        log::debug!("secrets tunnel: a connection ended: {e}");
                    }
                });
            }
            Some(done) = carried.join_next() => {
                if let Err(e) = done {
                    log::warn!("secrets tunnel: a connection panicked: {e}");
                }
            }
        }
    }
}

/// The proxy's CA, and a bundle of it with the system's CAs, in a folder of
/// their own that goes when this is dropped.
pub(super) struct CaFiles {
    dir: PathBuf,
    pub(super) ca: PathBuf,
    pub(super) bundle: PathBuf,
}

impl CaFiles {
    /// Writes `ca_pem` and the bundle of `system` and it. A missing system
    /// bundle leaves the proxy's CA alone in it.
    pub(super) fn write(ca_pem: &str, system: &Path) -> io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("thingy-proxy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let files = Self {
            ca: dir.join("thingy-ca.pem"),
            bundle: dir.join("ca-bundle.pem"),
            dir,
        };
        let system = std::fs::read_to_string(system).unwrap_or_else(|e| {
            log::warn!("secrets tunnel: reading {}: {e}", system.display());
            String::new()
        });

        std::fs::write(&files.ca, ca_pem)?;
        std::fs::write(&files.bundle, format!("{}\n{ca_pem}", system.trim_end()))?;
        Ok(files)
    }
}

impl Drop for CaFiles {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            log::debug!("secrets tunnel: removing {}: {e}", self.dir.display());
        }
    }
}

fn failed(reason: String) -> Reply {
    Reply::Failed {
        reason,
        missing: None,
    }
}

#[cfg(test)]
#[path = "../tests/desktop_tunnel.rs"]
mod tests;
