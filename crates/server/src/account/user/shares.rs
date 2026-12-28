//! The user's shares of a chat's text, and the keys they saved.

use super::User;
use crate::store::{CancelledShare, NewShare, ShareRow};
use anyhow::Result;
use iroh::EndpointId;
use uuid::Uuid;

impl User {
    pub(crate) async fn session_title(&self, session: Uuid) -> Result<Option<String>> {
        self.store.session_title(&self.key, session).await
    }

    pub(crate) async fn create_chat_share(&self, share: NewShare<'_>) -> Result<()> {
        self.store.create_chat_share(&self.key, share).await
    }

    pub(crate) async fn chat_shares(&self) -> Result<Vec<ShareRow>> {
        self.store.chat_shares(&self.key).await
    }

    pub(crate) async fn cancel_chat_share(&self, id: Uuid) -> Result<CancelledShare> {
        self.store.cancel_chat_share(&self.key, id).await
    }

    pub(crate) async fn share_person_key(&self, id: Uuid) -> Result<Option<EndpointId>> {
        self.store.share_person_key(&self.key, id).await
    }
}
