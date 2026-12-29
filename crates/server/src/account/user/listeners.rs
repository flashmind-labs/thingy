//! The user's event listeners.

use super::User;
use crate::store::{ListenerRow, NewListener, UpdateListener};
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

    /// `false` when the user has no listener `id`.
    pub async fn delete_listener(&self, id: Uuid) -> Result<bool> {
        self.store.delete_listener(&self.key, id).await
    }
}
