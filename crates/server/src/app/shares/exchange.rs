//! What sharing holds open while the server's endpoint runs: the peers that
//! wait here, and the tasks that ask other servers.

use super::Shares;
use iroh::{Endpoint, EndpointId, endpoint::Connection};
use std::{
    collections::{HashMap, hash_map::Entry},
    fmt,
    sync::{Arc, Mutex, Weak},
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
/// ends within seconds, so this bounds what strangers hold without a link.
const MAX_STRANGERS: usize = 64;
/// The same for one key, so one server cannot take every place. A server whose
/// user opens several links at once needs a few.
const MAX_STRANGERS_PER_KEY: usize = 8;
/// Peers with a valid secret that wait for an answer or take a copy, from
/// everyone together. They may stay for days, but cost only an idle connection.
/// `MAX_KEYS_PER_SHARE` keeps one leaked link from taking every place.
const MAX_HELD: usize = 256;
/// Keys that may ask for one share, refused ones too. It bounds the rows and
/// the notices one leaked link can cause; its user can cancel it and make
/// another.
pub(super) const MAX_KEYS_PER_SHARE: i64 = 32;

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
    /// The keys of the connections that have not shown a valid secret.
    strangers: Mutex<Vec<EndpointId>>,
    /// The peers on a share, one connection for each key and share.
    held: Mutex<HashMap<(Uuid, EndpointId), Arc<Held>>>,
    /// The tasks that ask for the shares users opened here, by share. They must
    /// not hold the exchange, which owns them.
    asking: Mutex<HashMap<Uuid, AbortOnDropHandle<()>>>,
}

/// A peer on a share.
#[derive(Default)]
struct Held {
    /// Its share may have changed: read it again.
    wake: Notify,
    /// The same key asked for the share again on a newer connection.
    replaced: CancellationToken,
}

/// A place among the strangers, until it is dropped.
pub(super) struct StrangerPlace<'a> {
    exchange: &'a Exchange,
    pub(super) key: EndpointId,
}

impl Drop for StrangerPlace<'_> {
    fn drop(&mut self) {
        let mut strangers = crate::lock(&self.exchange.strangers);

        if let Some(at) = strangers.iter().position(|key| *key == self.key) {
            strangers.swap_remove(at);
        }
    }
}

/// A peer's place on a share, until it is dropped.
pub(super) struct HeldPlace<'a> {
    exchange: &'a Exchange,
    at: (Uuid, EndpointId),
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

    /// Ends when a newer connection from the same key takes the place.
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
    /// A place for a connection from `key`; `None` when there are too many.
    pub(super) fn admit(&self, key: EndpointId) -> Option<StrangerPlace<'_>> {
        let mut strangers = crate::lock(&self.strangers);
        let own = strangers.iter().filter(|other| **other == key).count();

        if strangers.len() >= MAX_STRANGERS || own >= MAX_STRANGERS_PER_KEY {
            return None;
        }

        strangers.push(key);
        Some(StrangerPlace {
            exchange: self,
            key,
        })
    }

    /// Holds the peer with `key` on `share`, in place of its older connection;
    /// `None` when too many are held.
    pub(super) fn hold(
        &self,
        share: Uuid,
        key: EndpointId,
        sessions_deleted: watch::Receiver<()>,
    ) -> Option<HeldPlace<'_>> {
        let mut places = crate::lock(&self.held);
        let at = (share, key);

        if places.len() >= MAX_HELD && !places.contains_key(&at) {
            return None;
        }

        let held = Arc::<Held>::default();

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
