//! What Thingy asks a user's `tailscaled` over its control socket, the LocalAPI
//! that Tailscale's own command line uses.

use super::{TailscaleError, tunnel::Destination};
use crate::protocol::{TailscaleMachine, TailscaleState, TailscaleStatus};
use reqwest::{
    Client, Method, RequestBuilder, Response, StatusCode, Upgraded,
    header::{CONNECTION, UPGRADE},
};
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, net::IpAddr, path::Path, time::Duration};
use tokio::time::timeout;
use url::Host;

/// The name `tailscaled` wants to be called by on its socket.
const API: &str = "http://local-tailscaled.sock/localapi/v0";
/// Where users sign in: Tailscale itself.
const LOGIN_SERVER: &str = "https://controlplane.tailscale.com";
/// Thingy's name on every tailnet. Tailscale numbers a second one.
const HOSTNAME: &str = "thingy";
const ANSWER_WAIT: Duration = Duration::from_secs(10);
/// How long another machine may take to answer, the first time included.
const DIAL_WAIT: Duration = Duration::from_secs(20);

/// The control socket of one user's `tailscaled`.
#[derive(Clone)]
pub(super) struct Control(Client);

impl Control {
    pub(super) fn new(socket: &Path) -> reqwest::Result<Self> {
        thingy_proto::https::client()
            .unix_socket(socket)
            // A kept connection would be to a process that is gone.
            .pool_max_idle_per_host(0)
            .build()
            .map(Self)
    }

    pub(super) async fn status(&self) -> Result<Status, TailscaleError> {
        let answer = ask(self.request(Method::GET, "status"), ANSWER_WAIT).await?;
        succeeded(answer).await?.json().await.map_err(|error| {
            log::warn!("tailscale: unable to read the status: {error}");
            TailscaleError::Lost
        })
    }

    /// Asks for a page to sign in on, which `status` then tells.
    pub(super) async fn start_sign_in(&self) -> Result<(), TailscaleError> {
        // Signing out forgets these, so each sign-in sets them. Shields up lets
        // no machine on the tailnet connect to this server.
        let start = self.request(Method::POST, "start").json(&json!({
            "UpdatePrefs": {
                "ControlURL": LOGIN_SERVER,
                "Hostname": HOSTNAME,
                "WantRunning": true,
                "ShieldsUp": true,
                "CorpDNS": true,
            },
        }));
        succeeded(ask(start, ANSWER_WAIT).await?).await?;

        let sign_in = self.request(Method::POST, "login-interactive");
        succeeded(ask(sign_in, ANSWER_WAIT).await?).await?;
        Ok(())
    }

    pub(super) async fn sign_out(&self) -> Result<(), TailscaleError> {
        let sign_out = self.request(Method::POST, "logout");
        succeeded(ask(sign_out, ANSWER_WAIT).await?).await?;
        Ok(())
    }

    /// A connection to another machine on the tailnet.
    pub(super) async fn connect(&self, to: &Destination) -> Result<Upgraded, TailscaleError> {
        // Tailscale would dial anything, this server's own ports included. Only
        // the address of a listed machine goes to it.
        let address = self.status().await?.machine(to)?;
        let dial = self
            .request(Method::POST, "dial")
            .header(CONNECTION, "upgrade")
            .header(UPGRADE, "ts-dial")
            .header("Dial-Network", "tcp")
            .header("Dial-Host", address.to_string())
            .header("Dial-Port", to.port);
        let no_answer = || TailscaleError::NoAnswer(to.host.to_string(), to.port);
        let answer = timeout(DIAL_WAIT, dial.send())
            .await
            .map_err(|_| no_answer())?
            .map_err(lost)?;

        // Any other answer, a success included, connected nothing.
        if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
            return answer.upgrade().await.map_err(lost);
        }

        let said = answer.text().await.unwrap_or_default();
        Err(match said.contains("refused") {
            true => TailscaleError::Closed(to.host.to_string(), to.port),
            false => no_answer(),
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.0.request(method, format!("{API}/{path}"))
    }
}

async fn ask(request: RequestBuilder, limit: Duration) -> Result<Response, TailscaleError> {
    request.timeout(limit).send().await.map_err(lost)
}

async fn succeeded(answer: Response) -> Result<Response, TailscaleError> {
    let status = answer.status();

    if status.is_success() {
        return Ok(answer);
    }

    let said = answer.text().await.unwrap_or_default();
    log::warn!("tailscale: tailscaled answered {status}: {said}");
    Err(TailscaleError::Lost)
}

fn lost(error: reqwest::Error) -> TailscaleError {
    log::debug!("tailscale: the control socket failed: {error}");

    if error.is_connect() {
        TailscaleError::Starting
    } else {
        TailscaleError::Lost
    }
}

/// How far along `tailscaled` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(super) enum Backend {
    NeedsLogin,
    /// An admin of the tailnet approves each new machine.
    NeedsMachineAuth,
    Starting,
    Running,
    #[serde(other)]
    Other,
}

/// What `tailscaled` says of itself and the tailnet.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Status {
    #[serde(rename = "BackendState")]
    pub(super) backend: Backend,
    #[serde(rename = "AuthURL", default)]
    pub(super) auth_url: String,
    /// Whether it signed in before.
    #[serde(default)]
    have_node_key: bool,
    current_tailnet: Option<Tailnet>,
    #[serde(rename = "Self")]
    me: Option<Machine>,
    peer: Option<HashMap<String, Machine>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Tailnet {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Machine {
    #[serde(default)]
    host_name: String,
    /// Its full name with a dot at the end; empty when it has none.
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<IpAddr>>,
    #[serde(default)]
    online: bool,
    /// Someone else's machine, listed only because it uses one of the user's.
    sharee_node: Option<bool>,
}

impl Machine {
    fn full_name(&self) -> &str {
        self.dns_name.trim_end_matches('.')
    }

    /// Its name on the tailnet without the tailnet's own.
    fn short_name(&self) -> &str {
        self.full_name().split('.').next().unwrap_or_default()
    }

    fn is(&self, host: &Host) -> bool {
        let has = |address: IpAddr| self.addresses.iter().flatten().any(|own| *own == address);

        match host {
            Host::Domain(name) => {
                let name = name.trim_end_matches('.');
                !name.is_empty()
                    && (name.eq_ignore_ascii_case(self.full_name())
                        || name.eq_ignore_ascii_case(self.short_name()))
            }
            Host::Ipv4(address) => has((*address).into()),
            Host::Ipv6(address) => has((*address).into()),
        }
    }

    /// It as Settings lists it; `None` when nothing reaches it.
    fn listed(&self) -> Option<TailscaleMachine> {
        let first = self.addresses.iter().flatten().next()?;
        let named = !self.full_name().is_empty();

        Some(TailscaleMachine {
            name: match named {
                true => self.short_name().to_owned(),
                false => self.host_name.clone(),
            },
            address: match named {
                true => self.full_name().to_owned(),
                false => first.to_string(),
            },
            online: self.online,
        })
    }
}

impl Status {
    /// The address of the other machine that `to` names.
    pub(super) fn machine(&self, to: &Destination) -> Result<IpAddr, TailscaleError> {
        self.others()
            .find(|machine| machine.is(&to.host))
            .and_then(|machine| machine.addresses.iter().flatten().next().copied())
            .ok_or_else(|| TailscaleError::NotOnTailnet(to.host.to_string()))
    }

    fn others(&self) -> impl Iterator<Item = &Machine> {
        self.peer
            .iter()
            .flat_map(HashMap::values)
            .filter(|machine| machine.sharee_node != Some(true))
    }

    pub(super) fn into_state(self) -> TailscaleState {
        let status = match self.backend {
            Backend::NeedsLogin if !self.auth_url.is_empty() => TailscaleStatus::SigningIn,
            Backend::NeedsLogin if self.have_node_key => TailscaleStatus::Expired,
            Backend::NeedsLogin => TailscaleStatus::SignedOut,
            Backend::NeedsMachineAuth => TailscaleStatus::WaitingForApproval,
            Backend::Running => TailscaleStatus::Connected,
            Backend::Starting | Backend::Other => TailscaleStatus::Connecting,
        };
        let mut machines: Vec<_> = self.others().filter_map(Machine::listed).collect();
        machines.sort_by_cached_key(|machine| machine.name.to_lowercase());

        TailscaleState {
            unavailable: None,
            status,
            sign_in_url: (status == TailscaleStatus::SigningIn).then_some(self.auth_url),
            tailnet: self.current_tailnet.map(|tailnet| tailnet.name),
            address: self
                .me
                .map(|me| me.full_name().to_owned())
                .filter(|name| !name.is_empty()),
            machines,
        }
    }
}
