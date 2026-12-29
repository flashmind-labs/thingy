//! What sharing holds open while the server's endpoint runs: the peers that
//! wait here, and the tasks that ask other servers.

use super::Shares;
use anyhow::{Result, bail};
use iroh::{Endpoint, EndpointId, endpoint::Connection};
use std::{
    collections::{HashMap, hash_map::Entry},
    fmt,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    select,
    sync::{Notify, watch},
};
use tokio_util::{
    sync::{CancellationToken, WaitForCancellationFutureOwned},
    task::AbortOnDropHandle,
};
use uuid::Uuid;

/// Connections that have not shown a valid secret, from everyone together. Each
/// ends within seconds, or when a newer one needs its place, so this bounds what
/// strangers hold without a link and they cannot keep others out.
const MAX_STRANGERS: usize = 64;
/// The same for one key, so one server cannot take every place. A server whose
/// user opens several links at once needs a few.
const MAX_STRANGERS_PER_KEY: usize = 8;
/// Peers with a valid secret that wait for an answer or take a copy, from
/// everyone together. They may stay for days, but cost only an idle connection.
/// `MAX_REQUESTS_PER_SHARE` keeps one leaked link from taking every place.
const MAX_HELD: usize = 256;
/// The same on the shares of one user, so their links cannot keep out the peers of others. It
/// is room for all the requests of two links.
const MAX_HELD_PER_USER: usize = 64;
/// Requests that one share may have, refused ones too. It bounds the rows and
/// the notices one leaked link can cause; its user can cancel it and make
/// another.
pub(super) const MAX_REQUESTS_PER_SHARE: i64 = 32;
/// Commitments that one key may ask for one share with, those of all its users
/// together. Each new one changes a code that the user may be reading, and tells
/// their devices. A person who opens a link again uses one.
pub(super) const MAX_ASKS_PER_KEY: i64 = 16;

/// Runs sharing over one endpoint until it is dropped, which ends every task
/// that dials or waits.
pub(crate) struct ShareExchange {
    shares: Arc<Shares>,
    exchange: Arc<Exchange>,
    resuming: AbortOnDropHandle<()>,
}

impl fmt::Debug for ShareExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ShareExchange")
    }
}

impl ShareExchange {
    pub(super) fn start(shares: Arc<Shares>, endpoint: Endpoint) -> Self {
        let exchange = Arc::new(Exchange {
            endpoint,
            strangers: Mutex::default(),
            held: Mutex::default(),
            asking: Mutex::default(),
        });
        let resuming = tokio::spawn(shares.clone().resume(Arc::downgrade(&exchange)));
        Self {
            shares,
            exchange,
            resuming: AbortOnDropHandle::new(resuming),
        }
    }

    pub(super) fn downgrade(&self) -> Weak<Exchange> {
        Arc::downgrade(&self.exchange)
    }

    /// Ends the tasks that dial, before the endpoint closes under them.
    pub(crate) fn stop(&self) {
        self.resuming.abort();
        crate::lock(&self.exchange.asking).clear();
    }

    /// Answers another server that dialed in to ask for a share.
    pub(crate) async fn answer(&self, connection: Connection) {
        self.shares.answer_peer(&self.exchange, &connection).await;
    }
}

pub(super) struct Exchange {
    pub(super) endpoint: Endpoint,
    /// The connections that have not shown a valid secret, oldest first.
    strangers: Mutex<Vec<Arc<Stranger>>>,
    /// The peers on a share, one connection for each request: by share and card.
    held: Mutex<HashMap<(Uuid, Uuid), Arc<Held>>>,
    /// The tasks that ask for the shares users opened here, by share. They must
    /// not hold the exchange, which owns them.
    asking: Mutex<HashMap<Uuid, AbortOnDropHandle<()>>>,
}

/// A peer on a share.
struct Held {
    /// Who made its share.
    user: String,
    /// Its share may have changed: read it again.
    wake: Notify,
    /// The same request came again on a newer connection.
    replaced: CancellationToken,
}

struct Stranger {
    key: EndpointId,
    /// Whether this server waits for it, so it can go. Written under the lock on
    /// the strangers.
    silent: AtomicBool,
    /// Its place went to a newer connection.
    ended: CancellationToken,
}

/// A place among the strangers, until it is dropped.
pub(super) struct StrangerPlace<'a> {
    exchange: &'a Exchange,
    stranger: Arc<Stranger>,
}

impl StrangerPlace<'_> {
    pub(super) fn key(&self) -> EndpointId {
        self.stranger.key
    }

    /// Waits for the peer to do its part, which `part` ends with. It fails when a
    /// newer connection takes the place first: only here, so what follows a part
    /// is done whole.
    pub(super) async fn wait_for<T>(&self, part: impl Future<Output = Result<T>>) -> Result<T> {
        self.set_silent(true);

        let done = select! {
            done = part => done,
            () = self.stranger.ended.cancelled() => bail!("a newer connection has its place"),
        };

        if !self.set_silent(false) {
            bail!("a newer connection has its place");
        }

        done
    }

    /// Returns whether the place is still its own.
    fn set_silent(&self, silent: bool) -> bool {
        let _strangers = crate::lock(&self.exchange.strangers);
        self.stranger.silent.store(silent, Ordering::Relaxed);
        !self.stranger.ended.is_cancelled()
    }
}

impl Drop for StrangerPlace<'_> {
    fn drop(&mut self) {
        let mut strangers = crate::lock(&self.exchange.strangers);
        strangers.retain(|stranger| !Arc::ptr_eq(stranger, &self.stranger));
    }
}

/// A peer's place on a share, until it is dropped.
pub(super) struct HeldPlace<'a> {
    exchange: &'a Exchange,
    at: (Uuid, Uuid),
    held: Arc<Held>,
    sessions_deleted: watch::Receiver<()>,
}

impl HeldPlace<'_> {
    /// Waits until the share may have changed since the last wait: its user
    /// did something with it, or chats were deleted with their shares.
    pub(super) async fn changed(&mut self) {
        select! {
            () = self.held.wake.notified() => {}
            Ok(()) = self.sessions_deleted.changed() => {}
        }
    }

    /// Ends when a newer connection with the same request takes the place.
    pub(super) fn replaced(&self) -> WaitForCancellationFutureOwned {
        self.held.replaced.clone().cancelled_owned()
    }
}

impl Drop for HeldPlace<'_> {
    fn drop(&mut self) {
        // A newer connection may have the place by now.
        if let Entry::Occupied(place) = crate::lock(&self.exchange.held).entry(self.at)
            && Arc::ptr_eq(place.get(), &self.held)
        {
            place.remove();
        }
    }
}

impl Exchange {
    /// A place for a connection from `key`. When all are taken, it is that of the
    /// oldest one that this server waits for. `None` when the key has as many as
    /// it may, or no other can go.
    pub(super) fn admit(&self, key: EndpointId) -> Option<StrangerPlace<'_>> {
        let mut strangers = crate::lock(&self.strangers);
        let own = strangers.iter().filter(|other| other.key == key).count();

        if own >= MAX_STRANGERS_PER_KEY {
            return None;
        }

        if strangers.len() >= MAX_STRANGERS {
            let oldest = strangers
                .iter()
                .position(|other| other.silent.load(Ordering::Relaxed))?;
            strangers.remove(oldest).ended.cancel();
        }

        let stranger = Arc::new(Stranger {
            key,
            silent: AtomicBool::new(true),
            ended: CancellationToken::new(),
        });
        strangers.push(stranger.clone());
        Some(StrangerPlace {
            exchange: self,
            stranger,
        })
    }

    /// Holds the peer whose request has `card` on `user`'s `share`, in place of its older
    /// connection; `None` when too many are held, on their shares or on all.
    pub(super) fn hold(
        &self,
        user: &str,
        share: Uuid,
        card: Uuid,
        sessions_deleted: watch::Receiver<()>,
    ) -> Option<HeldPlace<'_>> {
        let mut places = crate::lock(&self.held);
        let at = (share, card);

        let of_user = places.values().filter(|held| held.user == user).count();
        let is_full = places.len() >= MAX_HELD || of_user >= MAX_HELD_PER_USER;

        if is_full && !places.contains_key(&at) {
            return None;
        }

        let held = Arc::new(Held {
            user: user.to_owned(),
            wake: Notify::new(),
            replaced: CancellationToken::new(),
        });

        if let Some(older) = places.insert(at, held.clone()) {
            older.replaced.cancel();
        }

        Some(HeldPlace {
            exchange: self,
            at,
            held,
            sessions_deleted,
        })
    }

    /// Wakes the peers held on `share`.
    pub(super) fn wake(&self, share: Uuid) {
        for ((on, _), held) in crate::lock(&self.held).iter() {
            if *on == share {
                // It is kept for a peer that is not waiting right now.
                held.wake.notify_one();
            }
        }
    }

    /// Ends the task that asks for `share`.
    pub(super) fn forget(&self, share: Uuid) {
        crate::lock(&self.asking).remove(&share);
    }

    /// Runs the task that asks for `share`, unless one runs. `afresh` replaces
    /// it: one that is about to end would not see that the share started over.
    pub(super) fn ask(&self, shares: &Arc<Shares>, share: Uuid, afresh: bool) {
        let mut asking = crate::lock(&self.asking);
        asking.retain(|_, task| !task.is_finished());

        if afresh || !asking.contains_key(&share) {
            let task = tokio::spawn(shares.clone().fetch(self.endpoint.clone(), share));
            asking.insert(share, AbortOnDropHandle::new(task));
        }
    }
}
