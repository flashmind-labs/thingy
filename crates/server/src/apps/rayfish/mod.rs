//! Each user's Rayfish networks: private networks between their machines,
//! which Thingy joins to reach the MCP servers on them. One `ray rootless`
//! runs per user, all the time, and lends its SOCKS5 proxy.

mod control;
mod process;

use crate::protocol::{
    RayfishInvite, RayfishMachine, RayfishMachineState, RayfishNetwork, RayfishNetworkState,
    RayfishState, SecretText,
};
use iroh::EndpointId;
use process::Home;
pub(crate) use process::Running;
use ray_proto::{
    GroupMode,
    invite::decode_invite_code,
    ipc::{IpcMessage, NetworkRole, NetworkStatus, NodeStatus, PeerState, PeerStatus},
};
use std::{
    fmt, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::watch, time::timeout};
use tokio_util::sync::CancellationToken;
use url::{Host, Url};

/// Where the server image keeps `ray`, and the user it runs as.
const BINARY: &str = "/usr/local/bin/ray";
const RUN_AS: &str = "rayfish";
/// The users' folders, on the volume that survives a redeploy.
const ROOT: &str = "/data/rayfish";
/// Thingy's name on every network. Rayfish numbers a second one.
const HOSTNAME: &str = "thingy";
/// How much of a key names a machine without a name.
const KEY_START: usize = 10;
/// How long an answer may take, and one that has to reach another machine.
const ANSWER_WAIT: Duration = Duration::from_secs(10);
const NETWORK_WAIT: Duration = Duration::from_secs(60);
/// How long a call waits for a process that is starting again.
const RESTART_WAIT: Duration = Duration::from_secs(5);
/// How long Settings waits for the networks.
const STATE_WAIT: Duration = Duration::from_secs(2);
/// How long an invite works.
const INVITE_SECS: u64 = 7 * 24 * 60 * 60;

/// Why Rayfish could not do something, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RayfishError {
    #[error("Rayfish is not part of this server. Use the Thingy server image to get it.")]
    Unavailable,
    #[error("Rayfish is starting. Try again in a moment.")]
    Starting,
    #[error("Join a network in Settings > Apps > Rayfish.")]
    NoNetwork,
    #[error("{0}")]
    Refused(String),
    #[error("Rayfish stopped answering. Try again in a moment.")]
    Lost,
}

/// Where Rayfish is on this server.
#[derive(Clone, Debug)]
pub(crate) struct Install {
    pub(crate) binary: PathBuf,
    /// Holds a folder for each user.
    pub(crate) root: PathBuf,
    /// The user and group `ray` runs as, since it refuses root.
    pub(crate) run_as: Option<(u32, u32)>,
}

impl Install {
    /// The one the server image has; `None` anywhere else.
    pub(crate) fn find() -> Option<Self> {
        // Only root may start a process as another user.
        let root = fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0);
        let run_as = ids_of(&fs::read_to_string("/etc/passwd").ok()?, RUN_AS)?;

        (root && Path::new(BINARY).is_file()).then(|| Self {
            binary: BINARY.into(),
            root: ROOT.into(),
            run_as: Some(run_as),
        })
    }
}

/// The user and group ids of `name` in the text of `/etc/passwd`.
fn ids_of(passwd: &str, name: &str) -> Option<(u32, u32)> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');

        if fields.next() != Some(name) {
            return None;
        }

        let mut ids = fields.skip(1).map(str::parse);
        Some((ids.next()?.ok()?, ids.next()?.ok()?))
    })
}

/// One user's Rayfish.
pub(crate) struct Rayfish {
    /// `None` when this server has no Rayfish.
    home: Option<Home>,
    /// The process running now; `None` while it starts.
    running: watch::Sender<Option<Running>>,
    /// Ends once `run` returned and its process is gone.
    ended: CancellationToken,
}

impl fmt::Debug for Rayfish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rayfish")
            .field("dir", &self.home.as_ref().map(|home| &home.dir))
            .field("running", &self.running.borrow().is_some())
            .finish()
    }
}

impl Rayfish {
    pub(crate) fn new(install: Option<Install>, user: &str) -> Arc<Self> {
        let home = install.and_then(|install| {
            let dir = process::dir_of(&install.root, user);

            if dir.is_none() {
                log::warn!("rayfish: this user id cannot name a folder; user={user:?}");
            }

            Some(Home { install, dir: dir? })
        });

        Arc::new(Self {
            home,
            running: watch::Sender::new(None),
            ended: CancellationToken::new(),
        })
    }

    /// Keeps the user's `ray` running until `stopped`.
    pub(crate) async fn run(self: Arc<Self>, stopped: CancellationToken) {
        let _ended = self.ended.clone().drop_guard();

        if let Some(home) = &self.home {
            home.keep_running(&self.running, &stopped).await;
        }
    }

    /// Waits until `run` is over.
    pub(crate) async fn ended(&self) {
        self.ended.cancelled().await;
    }

    /// The user's networks, or why there are none to show now. It answers
    /// soon, since Settings waits for it.
    pub(crate) async fn state(&self) -> RayfishState {
        let status = timeout(STATE_WAIT, self.status()).await;

        match status.unwrap_or(Err(RayfishError::Starting)) {
            Ok(status) => RayfishState {
                unavailable: None,
                networks: networks_of(status),
            },
            Err(error) => RayfishState {
                unavailable: Some(error.to_string()),
                networks: Vec::new(),
            },
        }
    }

    /// Makes a closed network: others join with an invite or an approval.
    pub(crate) async fn create(&self, name: &str) -> Result<(), RayfishError> {
        let create = IpcMessage::Create {
            mode: GroupMode::Restricted,
            name: Some(name.to_owned()),
            hostname: Some(HOSTNAME.to_owned()),
            transport: None,
        };

        match self.ask(create, NETWORK_WAIT).await? {
            IpcMessage::Created { .. } => Ok(()),
            _ => Err(RayfishError::Lost),
        }
    }

    /// Joins with an invite code, or asks to join with a network key.
    pub(crate) async fn join(&self, code: &SecretText) -> Result<(), RayfishError> {
        let code = code.expose().trim();
        let (network_key, invite, coordinator) = match decode_invite_code(code) {
            Ok(decoded) => (
                decoded.network_key,
                Some(decoded.secret),
                Some(decoded.coordinator),
            ),
            // Checked here, so a mistyped invite is never sent on and repeated.
            Err(_) => match code.parse::<EndpointId>() {
                Ok(key) => (key, None, None),
                Err(_) => {
                    return Err(RayfishError::Refused(
                        "That is not an invite code or a network key.".to_owned(),
                    ));
                }
            },
        };
        let join = IpcMessage::Join {
            network_key: network_key.to_string(),
            name: None,
            hostname: Some(HOSTNAME.to_owned()),
            transport: None,
            invite,
            coordinator,
            auto_accept_firewall: false,
            auto_accept_files: false,
        };

        match self.ask(join, NETWORK_WAIT).await? {
            // `Ok` means the request waits for someone on the network.
            IpcMessage::Joined { .. } | IpcMessage::Ok { .. } => Ok(()),
            _ => Err(RayfishError::Lost),
        }
    }

    /// A code that lets one machine join `network`.
    pub(crate) async fn invite(&self, network: &str) -> Result<RayfishInvite, RayfishError> {
        let invite = IpcMessage::InviteCreate {
            network: network.to_owned(),
            expires_secs: INVITE_SECS,
            hostname: None,
            reusable: false,
        };

        match self.ask(invite, ANSWER_WAIT).await? {
            IpcMessage::InviteCreated {
                code, expires_secs, ..
            } => Ok(RayfishInvite {
                code: SecretText::new(code),
                expires_secs,
            }),
            _ => Err(RayfishError::Lost),
        }
    }

    pub(crate) async fn leave(&self, network: &str) -> Result<(), RayfishError> {
        let leave = IpcMessage::Leave {
            name: network.to_owned(),
        };

        match self.ask(leave, NETWORK_WAIT).await? {
            IpcMessage::Ok { .. } => Ok(()),
            _ => Err(RayfishError::Lost),
        }
    }

    /// Where the proxy listens now; `None` while `ray` starts.
    pub(crate) fn address(&self) -> Option<String> {
        self.running
            .borrow()
            .as_ref()
            .map(|now| now.address.clone())
    }

    /// The proxy that reaches the user's networks. It listens somewhere else
    /// each time `ray` starts, so ask again for each connection.
    pub(crate) async fn proxy(&self) -> Result<Running, RayfishError> {
        let status = self.status().await?;

        if status.networks.is_empty() && status.inactive_networks.is_empty() {
            return Err(RayfishError::NoNetwork);
        }

        let (_, running) = self.running().await?;
        Ok(running)
    }

    /// What to tell the user when nothing answered at `url`. A machine lets no
    /// one in by default, so this gives the rule that lets Thingy in.
    pub(crate) async fn no_answer(&self, url: &str) -> String {
        let url = Url::parse(url).ok();
        let host = url
            .as_ref()
            .and_then(Url::host_str)
            .unwrap_or("The machine");
        let port = url.as_ref().and_then(Url::port_or_known_default);
        let port = port.map_or_else(|| "*".to_owned(), |port| port.to_string());
        // Rayfish numbers a second machine of the same name, such as thingy-1.
        let me = self
            .state()
            .await
            .networks
            .into_iter()
            .filter(|network| host.ends_with(&format!(".{}.ray", network.name)))
            .find_map(|network| Some(network.address?.split('.').next()?.to_owned()))
            .unwrap_or_else(|| HOSTNAME.to_owned());

        format!(
            "{host} did not answer over Rayfish. Check that it is online and that the server runs \
             there. If it is, let Thingy in by running this on it: \
             ray firewall add in allow --proto tcp --port {port} --peer {me}"
        )
    }

    async fn status(&self) -> Result<NodeStatus, RayfishError> {
        match self.ask(IpcMessage::Status, ANSWER_WAIT).await? {
            IpcMessage::StatusResponse(status) => Ok(status),
            _ => Err(RayfishError::Lost),
        }
    }

    async fn ask(&self, message: IpcMessage, limit: Duration) -> Result<IpcMessage, RayfishError> {
        let (home, _) = self.running().await?;
        control::ask(&home.socket(), message, limit).await
    }

    /// The process running now, waiting a little for one that is starting.
    async fn running(&self) -> Result<(&Home, Running), RayfishError> {
        let home = self.home.as_ref().ok_or(RayfishError::Unavailable)?;
        let mut running = self.running.subscribe();
        let ready = timeout(RESTART_WAIT, running.wait_for(Option::is_some)).await;

        match ready {
            Ok(Ok(running)) => {
                let running = running.clone().ok_or(RayfishError::Starting)?;
                Ok((home, running))
            }
            _ => Err(RayfishError::Starting),
        }
    }
}

/// Whether `url` is at a machine on a Rayfish network: a `.ray` name, or an
/// address in 200::/7, which Rayfish gives its machines.
pub(crate) fn reaches(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };

    match url.host() {
        Some(Host::Domain(name)) => name.ends_with(".ray"),
        Some(Host::Ipv6(ip)) => ip.segments()[0] & 0xfe00 == 0x0200,
        Some(Host::Ipv4(_)) | None => false,
    }
}

fn networks_of(status: NodeStatus) -> Vec<RayfishNetwork> {
    let only_named = |name: String, state| RayfishNetwork {
        name,
        state,
        machines: 0,
        can_invite: false,
        address: None,
        peers: Vec::new(),
    };
    // A direct link between two machines is not a network to list.
    let up = status
        .networks
        .into_iter()
        .filter(|network| network.role != NetworkRole::Direct)
        .map(connected);
    let coming = status
        .inactive_networks
        .into_iter()
        .map(|network| only_named(network.name, RayfishNetworkState::Connecting));
    let waiting = status
        .pending_networks
        .into_iter()
        .map(|key| only_named(key, RayfishNetworkState::WaitingForApproval));

    up.chain(coming).chain(waiting).collect()
}

fn connected(network: NetworkStatus) -> RayfishNetwork {
    let others = network.member_count.saturating_sub(1);
    let address = network
        .my_hostname
        .map(|host| format!("{host}.{}.ray", network.name));
    let mut peers: Vec<_> = network
        .peers
        .into_iter()
        .map(|peer| machine(peer, &network.name))
        .collect();
    // Machines without a name come last.
    peers.sort_by_cached_key(|(named, machine)| (!named, machine.name.to_lowercase()));

    RayfishNetwork {
        state: RayfishNetworkState::Connected,
        machines: u32::try_from(others).unwrap_or(u32::MAX),
        can_invite: network.role == NetworkRole::Coordinator,
        address,
        peers: peers.into_iter().map(|(_, machine)| machine).collect(),
        name: network.name,
    }
}

/// `peer` as Settings lists it, and whether it has a name.
fn machine(peer: PeerStatus, network: &str) -> (bool, RayfishMachine) {
    let state = match peer.state {
        PeerState::Active => RayfishMachineState::Connected,
        PeerState::Idle => RayfishMachineState::Idle,
        PeerState::Offline => RayfishMachineState::Offline,
    };
    let named = peer.hostname.is_some();
    let (name, address) = match peer.hostname {
        Some(host) => {
            let address = format!("{host}.{network}.ray");
            (host, address)
        }
        None => (
            peer.endpoint_id.to_string()[..KEY_START].to_owned(),
            peer.ipv6.to_string(),
        ),
    };

    (
        named,
        RayfishMachine {
            name,
            address,
            state,
        },
    )
}

#[cfg(test)]
#[path = "../../tests/apps_rayfish.rs"]
pub(crate) mod tests;
