//! The user's shares of a chat's text, the ones they opened, and the keys they saved.

use super::User;
use crate::{
    protocol::Session,
    store::{
        CancelledShare, IncomingRow, NewIncoming, NewShare, NotAnswered, PersonRow, RequestRow,
        ShareRow,
    },
};
use anyhow::Result;
use iroh::EndpointId;
use uuid::Uuid;

impl User {
    pub(crate) async fn session_title(&self, session: Uuid) -> Result<Option<String>> {
        self.store.session_title(&self.key, session).await
    }

    pub(crate) async fn create_chat_share(&self, share: NewShare<'_>) -> Result<bool> {
        self.store.create_chat_share(&self.key, share).await
    }

    pub(crate) async fn chat_shares(&self) -> Result<Vec<ShareRow>> {
        self.store.chat_shares(&self.key).await
    }

    pub(crate) async fn cancel_chat_share(&self, id: Uuid) -> Result<CancelledShare> {
        self.store.cancel_chat_share(&self.key, id).await
    }

    pub(crate) async fn share_requests(&self) -> Result<Vec<RequestRow>> {
        self.store.share_requests(&self.key).await
    }

    pub(crate) async fn approve_share_request(
        &self,
        id: Uuid,
        save_as: Option<&str>,
    ) -> Result<Option<Uuid>> {
        self.store
            .approve_share_request(&self.key, id, save_as)
            .await
    }

    pub(crate) async fn refuse_share_request(&self, id: Uuid) -> Result<Option<Uuid>> {
        self.store.refuse_share_request(&self.key, id).await
    }

    pub(crate) async fn share_people(&self) -> Result<Vec<PersonRow>> {
        self.store.share_people(&self.key).await
    }

    pub(crate) async fn remove_share_person(&self, id: Uuid) -> Result<Option<Vec<Uuid>>> {
        self.store.remove_share_person(&self.key, id).await
    }

    pub(crate) async fn open_incoming_share(&self, share: NewIncoming<'_>) -> Result<bool> {
        self.store.open_incoming_share(&self.key, share).await
    }

    pub(crate) async fn incoming_share(
        &self,
        sender: &EndpointId,
        secret_hash: &[u8],
    ) -> Result<Option<IncomingRow>> {
        self.store
            .incoming_share(&self.key, sender, secret_hash)
            .await
    }

    pub(crate) async fn incoming_shares(&self, copy_of: Option<Uuid>) -> Result<Vec<IncomingRow>> {
        self.store.incoming_shares(&self.key, copy_of).await
    }

    pub(crate) async fn add_incoming_share(
        &self,
        id: Uuid,
    ) -> Result<Result<Session, NotAnswered>> {
        self.store.add_incoming_share(&self.key, id).await
    }

    pub(crate) async fn discard_incoming_share(&self, id: Uuid) -> Result<Result<(), NotAnswered>> {
        self.store.discard_incoming_share(&self.key, id).await
    }

    /// Who shared `chat` with the user: a saved name or a share code. `None` for
    /// a chat that is not a copy.
    pub(crate) async fn shared_from(&self, chat: Uuid) -> Result<Option<String>> {
        self.store.shared_from(chat).await
    }
}
