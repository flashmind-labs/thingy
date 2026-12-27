//! Carries an HTTP client's connections to one port of one machine on the
//! tailnet. The client connects to a socket in the user's private folder, so no
//! other process on this server can take the same way.

use super::{TailscaleError, control::Control, process::Home};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tokio::{
    net::{UnixListener, UnixStream},
    task::JoinSet,
};
use tokio_util::task::AbortOnDropHandle;
use url::{Host, Url};
use uuid::Uuid;

/// A machine and port, as a server's URL names them.
#[derive(Clone, Debug)]
pub(super) struct Destination {
    pub(super) host: Host,
    pub(super) port: u16,
}

impl Destination {
    pub(super) fn of(url: &str) -> Result<Self, TailscaleError> {
        let parts = Url::parse(url).ok().and_then(|url| {
            Some(Self {
                host: url.host()?.to_owned(),
                port: url.port_or_known_default()?,
            })
        });
        parts.ok_or_else(|| TailscaleError::NotOnTailnet(url.to_owned()))
    }
}

/// It closes, with every connection through it, when dropped.
pub(crate) struct Tunnel {
    path: PathBuf,
    _carrying: AbortOnDropHandle<()>,
}

impl Tunnel {
    pub(super) fn open(home: &Home, to: Destination) -> io::Result<Self> {
        let path = home
            .tunnels()?
            .join(format!("{}.sock", Uuid::new_v4().simple()));
        let listener = UnixListener::bind(&path)?;
        let carrying = tokio::spawn(carry(listener, home.control.clone(), to));

        Ok(Self {
            path,
            _carrying: AbortOnDropHandle::new(carrying),
        })
    }

    /// The socket a client connects to in place of the machine.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether a sign-out removed it.
    pub(crate) fn closed(&self) -> bool {
        !self.path.exists()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // A sign-out may have removed it already.
        let _ = fs::remove_file(&self.path);
    }
}

async fn carry(listener: UnixListener, control: Control, to: Destination) {
    let mut open = JoinSet::new();

    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((client, _)) => {
                    open.spawn(join(client, control.clone(), to.clone()));
                }
                Err(error) => {
                    log::warn!("tailscale: a tunnel closed: {error}");
                    return;
                }
            },
            Some(_) = open.join_next() => {}
        }
    }
}

/// Joins `client` to the machine until either side is done. Dropping `client`
/// is how it learns that nothing answered.
async fn join(mut client: UnixStream, control: Control, to: Destination) {
    match control.connect(&to).await {
        Ok(mut machine) => {
            let ended = tokio::io::copy_bidirectional(&mut client, &mut machine).await;

            if let Err(error) = ended {
                log::debug!("tailscale: a connection broke: {error}");
            }
        }
        Err(error) => log::debug!("tailscale: unable to connect: {error}"),
    }
}
