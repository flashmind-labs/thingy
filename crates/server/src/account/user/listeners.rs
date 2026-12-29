//! The user's event listeners.

use super::User;
use crate::store::{EventRow, ListenerRow, NewListener, UpdateListener};
use anyhow::Result;
use uuid::Uuid;

impl User {
    pub async fn listeners(&self) -> Result<Vec<ListenerRow>> {
        self.store.listeners(&self.key).await
    }

    pub async fn create_listener(&self, new: NewListener<'_>) -> Result<Uuid> {
        self.store.create_listener(&self.key, new).await
    }

    /// `false` when the user has no listener `id`.
    pub async fn update_listener(&self, id: Uuid, change: UpdateListener<'_>) -> Result<bool> {
        self.store.update_listener(&self.key, id, change).await
    }

    /// Whether listener `id` may start its routine now, counting it if so.
    pub(crate) async fn take_listener_wake(&self, id: Uuid) -> Result<bool> {
        self.store.take_listener_wake(&self.key, id).await
    }

    /// Uncounts the last start of listener `id`, which came to nothing.
    pub(crate) async fn give_back_listener_wake(&self, id: Uuid) -> Result<()> {
        self.store.give_back_listener_wake(&self.key, id).await
    }

    /// Takes everything else listener `id` has pending or waiting into triage.
    pub(crate) async fn claim_listener_events(&self, id: Uuid) -> Result<Vec<EventRow>> {
        self.store.claim_listener_events(&self.key, id).await
    }

    /// Queues again what waited for a listener that may start its routine now.
    pub(crate) async fn release_listener_events(&self) -> Result<u64> {
        self.store.release_listener_events(&self.key).await
    }

    /// `false` when the user has no listener `id`.
    pub async fn delete_listener(&self, id: Uuid) -> Result<bool> {
        self.store.delete_listener(&self.key, id).await
    }
}
