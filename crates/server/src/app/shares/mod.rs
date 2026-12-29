//! Sharing a chat's text with another server, straight over iroh. One user makes
//! a link (`made`), another server opens it (`opened`) and asks for the copy,
//! and this server answers it (`peers`) once its user approved.

mod copy;
mod exchange;
mod made;
mod opened;
mod peers;
mod wire;

use super::{Reach, UserNotice};
use crate::{
    account::credentials::CredentialKey,
    protocol::{ApiError, Notice, ShareSecret},
    store::{EndedShares, Store},
};
use exchange::Exchange;
use iroh::Endpoint;
use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::sync::{Semaphore, broadcast};
use uuid::Uuid;

pub(crate) use exchange::ShareExchange;

/// The longest name of a server that a request carries, in characters.
const MAX_NAME_CHARS: usize = 64;

/// Copies from other servers that are checked at once. Each takes a core for up
/// to a few seconds, so more wait their turn.
const MAX_CHECKS: usize = 2;

/// Whether the config lets this server share: a link names its iroh endpoint
/// ID, which must be the same after a restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sharing {
    /// It may, while its endpoint runs.
    On,
    /// The config has `iroh = false`.
    IrohOff,
    /// No `secret_key` is saved.
    #[default]
    NoSecretKey,
}

impl Sharing {
    pub fn new(iroh: bool, saved_key: bool) -> Self {
        match (iroh, saved_key) {
            (false, _) => Self::IrohOff,
            (true, false) => Self::NoSecretKey,
            (true, true) => Self::On,
        }
    }
}

/// The times sharing keeps; tests use shorter ones.
#[derive(Debug, Clone, Copy)]
pub struct ShareTimes {
    /// How long a link works, and how long a server that opened one asks.
    pub life: Duration,
    /// The wait before the sender's server is dialed again, which doubles up
    /// to `redial_most`.
    pub redial: Duration,
    pub redial_most: Duration,
    /// How long a server that dialed in has to send its request.
    pub request: Duration,
    /// How long the sender's server has to take the receipt and say so.
    pub receipt: Duration,
}

impl Default for ShareTimes {
    fn default() -> Self {
        Self {
            life: Duration::from_secs(7 * 24 * 60 * 60),
            redial: Duration::from_secs(5),
            redial_most: Duration::from_secs(5 * 60),
            request: Duration::from_secs(5),
            receipt: Duration::from_secs(30),
        }
    }
}

/// What a server keeps of a link's secret, to know it again.
fn secret_hash(secret: &ShareSecret) -> [u8; 32] {
    blake3::hash(&secret.0).into()
}

/// Sharing for the signed-in user, and for the servers that ask. Every method
/// for a user takes the signed-in one, and a chat or share of anyone else is
/// not found.
pub struct Shares {
    sharing: Sharing,
    times: ShareTimes,
    store: Store,
    notifications: broadcast::Sender<UserNotice>,
    credential_key: Arc<CredentialKey>,
    /// What this server calls itself to one it asks.
    name: Option<String>,
    /// Bounds the checks of copies from other servers.
    checks: Arc<Semaphore>,
    /// Set while the server's endpoint runs; `ShareExchange` owns it.
    exchange: Mutex<Weak<Exchange>>,
}

/// What `Shares` is built from.
pub(crate) struct SharesSetup {
    pub(crate) sharing: Sharing,
    pub(crate) times: ShareTimes,
    pub(crate) store: Store,
    pub(crate) notifications: broadcast::Sender<UserNotice>,
    pub(crate) credential_key: Arc<CredentialKey>,
    /// The name the owner gave the server.
    pub(crate) name: Option<String>,
}

impl Shares {
    pub(crate) fn new(setup: SharesSetup) -> Self {
        Self {
            sharing: setup.sharing,
            times: setup.times,
            store: setup.store,
            notifications: setup.notifications,
            credential_key: setup.credential_key,
            name: setup
                .name
                .and_then(|name| copy::plain_line(&name, MAX_NAME_CHARS)),
            checks: Arc::new(Semaphore::new(MAX_CHECKS)),
            exchange: Mutex::default(),
        }
    }

    /// Turns sharing on over `endpoint`, and asks again for the shares that
    /// still wait. It is on until the returned value is dropped. `None` when
    /// the config keeps sharing off.
    pub(crate) fn start(self: &Arc<Self>, endpoint: Endpoint) -> Option<ShareExchange> {
        if self.sharing != Sharing::On {
            return None;
        }

        let started = ShareExchange::start(self.clone(), endpoint);
        *crate::lock(&self.exchange) = started.downgrade();
        Some(started)
    }

    /// The running exchange, or what keeps sharing off.
    fn exchange(&self) -> Result<Arc<Exchange>, ApiError> {
        let needs = match self.sharing {
            Sharing::On => match crate::lock(&self.exchange).upgrade() {
                Some(exchange) => return Ok(exchange),
                None => "sharing is off: the server could not start iroh, see its log",
            },
            Sharing::IrohOff => "sharing needs iroh: set iroh = true in the server's config",
            Sharing::NoSecretKey => {
                "sharing needs a saved key: set secret_key in the server's config"
            }
        };
        Err(ApiError::bad_request(needs))
    }

    /// Makes the peers that wait on `share` look at it again.
    fn wake(&self, share: Uuid) {
        if let Ok(exchange) = self.exchange() {
            exchange.wake(share);
        }
    }

    /// Ends the connections and the tasks of `ended`, which are no longer saved.
    pub(super) fn let_go(&self, ended: &EndedShares) {
        let Ok(exchange) = self.exchange() else {
            return;
        };

        for share in &ended.made {
            exchange.wake(*share);
        }

        for share in &ended.opened {
            exchange.forget(*share);
        }
    }

    /// Tells `user`'s apps to read their shares again.
    fn changed(&self, user: &str) {
        // Nobody listening just means no app is online; it reads on connect.
        let _ = self.notifications.send(UserNotice::changed(user, ""));
    }

    /// Shows `user` a notice. It never holds a chat's text or title.
    fn notify(&self, user: &str, title: &str, body: &str) {
        let _ = self.notifications.send(UserNotice {
            user: user.to_owned(),
            notice: Notice {
                title: title.to_owned(),
                body: body.to_owned(),
                session_id: String::new(),
                app: None,
                approval: None,
                changed: false,
                group: false,
                waiting: false,
            },
            desktop: None,
            to: Reach::Everyone,
        });
    }
}
