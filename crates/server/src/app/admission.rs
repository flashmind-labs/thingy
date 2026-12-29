//! Admitting a key: sign-in, linking and the server's owner.

use super::{Admission, App, SignedIn};
use crate::{
    account::instance::Instance,
    protocol::DeviceKind,
    store::{Account, SignIn},
};
use anyhow::Result;
use iroh::EndpointId;
use std::sync::Arc;

impl App {
    /// The user `endpoint` is, started on first connection; `None` for a removed or refused key.
    pub async fn sign_in(self: &Arc<Self>, endpoint: &EndpointId) -> Result<Option<SignedIn>> {
        Ok(match self.admit(endpoint).await? {
            Admission::SignedIn(signed_in) => Some(signed_in),
            Admission::Revoked | Admission::NotInvited | Admission::Guest => None,
        })
    }

    /// Who `endpoint` signs in as: the owner's and the members' keys sign in, the first key to connect owns a
    /// server nobody owns, and any other key is a guest that may only join with a code.
    pub async fn admit(self: &Arc<Self>, endpoint: &EndpointId) -> Result<Admission> {
        self.admit_key(endpoint, true).await
    }

    /// Like [`Self::admit`], but never claims an unowned server for an unknown key.
    /// Used by browser WebSocket sessions so opening the web page cannot hijack an unowned server.
    pub async fn admit_existing(self: &Arc<Self>, endpoint: &EndpointId) -> Result<Admission> {
        self.admit_key(endpoint, false).await
    }

    async fn admit_key(
        self: &Arc<Self>,
        endpoint: &EndpointId,
        allow_claim: bool,
    ) -> Result<Admission> {
        let sign_in = match self.store.linked_sign_in(endpoint).await? {
            Some(sign_in) => sign_in,
            None if allow_claim => match self.claim_new(endpoint).await? {
                Some(sign_in) => sign_in,
                None => return Ok(Admission::Guest),
            },
            None => return Ok(Admission::Guest),
        };
        Ok(match sign_in {
            SignIn::Account {
                account,
                device,
                primary,
            } => {
                if !self.owns(&account, endpoint).await? && !self.may_sign_in(&account.id).await? {
                    return Ok(Admission::NotInvited);
                }

                Admission::SignedIn(self.signed_in(&account, device, primary))
            }
            SignIn::Revoked => Admission::Revoked,
        })
    }

    /// Whether `account` is the admin's or an active member's. Before anyone claimed the
    /// server, every account may.
    pub(crate) async fn may_sign_in(&self, account: &str) -> Result<bool> {
        match self.instance_owner().await? {
            Some(owner) if owner != account => self.store.is_active_member(account).await,
            _ => Ok(true),
        }
    }

    pub(super) fn signed_in(
        self: &Arc<Self>,
        account: &Account,
        device: DeviceKind,
        primary: bool,
    ) -> SignedIn {
        SignedIn {
            user: self.start_user(account),
            device,
            primary,
        }
    }

    /// The server's owner settings.
    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// The owner's account, read once and then kept.
    pub async fn instance_owner(&self) -> Result<Option<String>> {
        match self.store.access().admin() {
            Some(owner) => Ok(Some(owner)),
            None => self.store.instance_owner().await,
        }
    }

    /// Makes `endpoint` the owner's new account when nobody owns the instance and the config allows.
    pub(super) async fn claim_new(&self, endpoint: &EndpointId) -> Result<Option<SignIn>> {
        let instance = &self.instance;

        if instance.owner_key().is_some_and(|key| key != endpoint)
            || self.instance_owner().await?.is_some()
        {
            log::info!("refused a key that is not the owner's; key={endpoint}");
            return Ok(None);
        }

        let claimed = self.store.claim_instance_new(endpoint).await?;

        if let Some(SignIn::Account { account, .. }) = &claimed {
            log::info!("instance claimed; user={} key={endpoint}", account.id);
        }

        Ok(claimed)
    }

    /// Whether `account` owns the instance, claiming it when unowned and the config allows this key.
    pub(super) async fn owns(&self, account: &Account, endpoint: &EndpointId) -> Result<bool> {
        let instance = &self.instance;

        if let Some(owner) = self.instance_owner().await? {
            return Ok(owner == account.id);
        }

        if instance.owner_key().is_some_and(|key| key != endpoint) {
            return Ok(false);
        }

        if self.store.claim_instance(&account.id, endpoint).await? {
            log::info!("instance claimed; user={} key={endpoint}", account.id);
            return Ok(true);
        }
        // Another key claimed it a moment ago.
        Ok(self.instance_owner().await?.as_deref() == Some(account.id.as_str()))
    }
}
