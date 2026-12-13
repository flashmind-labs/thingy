//! The user's devices, keys and recorded machines.

use super::User;
use crate::store::{LinkKey, NewKey, NewNode, NodeRow, PushDevice};
use anyhow::Result;

impl User {
    /// Saves a phone's push token, replacing the one it had.
    pub async fn register_device(&self, device: PushDevice<'_>) -> Result<()> {
        self.store.register_device(&self.key, device).await
    }

    /// Removes a phone's push token; `false` when it was not registered.
    pub async fn unregister_device(&self, device_id: &str) -> Result<bool> {
        self.store.unregister_device(&self.key, device_id).await
    }

    /// Links another device's key to this account.
    pub async fn link_key(&self, key: NewKey<'_>) -> Result<LinkKey> {
        self.store.link_key(&self.key, key).await
    }

    /// Records that a node said hello.
    pub async fn node_connected(&self, node: NewNode<'_>) -> Result<()> {
        self.store.node_connected(&self.key, node).await
    }

    pub async fn nodes(&self) -> Result<Vec<NodeRow>> {
        self.store.nodes(&self.key).await
    }
}
