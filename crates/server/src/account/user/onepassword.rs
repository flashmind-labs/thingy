//! The user's 1Password Service Account integration, stored sealed in
//! `user_integrations`. Only item metadata is cached; secret values are
//! revealed via `op item get --reveal` strictly on demand when leased.

use super::{User, apps::key_last4};
use crate::{
    apps::{
        internal,
        onepassword::{Install, ListedVaults, OnePasswordError, OnePasswordItem},
    },
    protocol::{ApiError, OnePasswordState},
    store::SecretRow,
};
use secrecy::{ExposeSecret, SecretString};
use std::{sync::Arc, time::Duration};

/// Provider name in `user_integrations` for a user's 1Password Service Account token.
const PROVIDER: &str = "onepassword";
/// How long a listed 1Password vault metadata snapshot stays fresh before reloading.
const CACHE_TTL: Duration = Duration::from_secs(60);

/// What 1Password last listed.
#[derive(Clone, Default)]
pub(super) struct Listing {
    vaults: ListedVaults,
    /// Why the newest try failed, when it did; `vaults` is then from the one before.
    error: Option<String>,
}

impl User {
    /// Current state of the user's 1Password integration (never returns the token or secret values).
    pub async fn onepassword_state(&self) -> Result<OnePasswordState, ApiError> {
        let Some(install) = Install::find() else {
            return Ok(unavailable_state());
        };

        let last4 = self
            .store
            .get_integration_last4(&self.key, PROVIDER)
            .await
            .map_err(internal("read 1Password integration"))?;

        let Some(last4) = last4 else {
            return Ok(disconnected_state());
        };

        let listing = self.onepassword_listing(&install, CACHE_TTL).await;
        Ok(connected_state(last4, &listing))
    }

    /// Connects 1Password with a Service Account token after verifying it live
    /// (metadata only, no secret values revealed), or disconnects when `token` is `None`.
    pub async fn set_onepassword(
        &self,
        token: Option<SecretString>,
    ) -> Result<OnePasswordState, ApiError> {
        let trimmed = token
            .map(|s| s.expose_secret().trim().to_owned())
            .filter(|s| !s.is_empty());

        let Some(raw) = trimmed else {
            self.store
                .delete_integration(&self.key, PROVIDER)
                .await
                .map_err(internal("remove 1Password token"))?;
            self.user_onepassword.clear();
            log::info!("the user disconnected 1Password; user={self}");
            return self.onepassword_state().await;
        };

        let Some(install) = Install::find() else {
            return Err(ApiError::bad_request(
                OnePasswordError::Unavailable.to_string(),
            ));
        };

        let secret = SecretString::from(raw.clone());
        let vaults = install
            .list(&secret)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        let last4 = key_last4(&raw);
        self.store
            .save_integration(&self.key, &self.credential_key, PROVIDER, &secret, &last4)
            .await
            .map_err(internal("save 1Password token"))?;
        let listing = Arc::new(Listing {
            vaults,
            error: None,
        });
        self.user_onepassword.set(listing.clone());
        log::info!(
            "the user connected 1Password ({} vault(s), {} secret(s)); user={self}",
            listing.vaults.vaults.len(),
            listing.vaults.items.len()
        );
        Ok(connected_state(last4, &listing))
    }

    /// Forces a fresh metadata read of vaults and items from 1Password.
    pub async fn refresh_onepassword(&self) -> Result<OnePasswordState, ApiError> {
        let Some(install) = Install::find() else {
            return Ok(unavailable_state());
        };

        let last4 = self
            .store
            .get_integration_last4(&self.key, PROVIDER)
            .await
            .map_err(internal("read 1Password integration"))?;

        let Some(last4) = last4 else {
            return Ok(disconnected_state());
        };

        let listing = self.onepassword_listing(&install, Duration::ZERO).await;
        Ok(connected_state(last4, &listing))
    }

    /// Display rows for the user's 1Password secrets (metadata only, no values revealed).
    pub(super) async fn onepassword_secret_rows(&self) -> Vec<SecretRow> {
        self.onepassword_items()
            .await
            .into_iter()
            .map(|item| item.row)
            .collect()
    }

    /// Metadata for the user's 1Password items (empty when disconnected or unavailable).
    pub(crate) async fn onepassword_items(&self) -> Vec<OnePasswordItem> {
        let Some(install) = Install::find() else {
            return Vec::new();
        };

        let listing = self.onepassword_listing(&install, CACHE_TTL).await;
        listing.vaults.items.clone()
    }

    /// Reveals a single 1Password item's secret value on demand for an approved proxy lease.
    pub(crate) async fn reveal_onepassword_secret(
        &self,
        item_id: &str,
        vault_id: &str,
    ) -> Result<SecretString, OnePasswordError> {
        let install = Install::find().ok_or(OnePasswordError::Unavailable)?;
        let token = self
            .store
            .get_integration(&self.key, &self.credential_key, PROVIDER)
            .await
            .map_err(|error| OnePasswordError::Unreachable(error.to_string()))?
            .map(|(token, _)| token)
            .ok_or(OnePasswordError::Unauthorized)?;

        install.reveal(&token, item_id, vault_id).await
    }

    /// What 1Password lists, kept when it is younger than `lasts`; empty when disconnected.
    async fn onepassword_listing(&self, install: &Install, lasts: Duration) -> Arc<Listing> {
        let read = async {
            let saved = self
                .store
                .get_integration(&self.key, &self.credential_key, PROVIDER)
                .await
                .inspect_err(|error| {
                    log::warn!("onepassword: unable to read saved token: {error:#}; user={self}");
                })
                .ok()?;
            let Some((token, _)) = saved else {
                self.user_onepassword.clear();
                return None;
            };

            Some(Arc::new(match install.list(&token).await {
                Ok(vaults) => Listing {
                    vaults,
                    error: None,
                },
                Err(error) => {
                    log::warn!("onepassword: failed to list items: {error}; user={self}");
                    let last = self.user_onepassword.last().unwrap_or_default();
                    Listing {
                        vaults: last.vaults.clone(),
                        error: Some(error.to_string()),
                    }
                }
            }))
        };
        self.user_onepassword
            .get(lasts, read)
            .await
            .unwrap_or_default()
    }
}

fn unavailable_state() -> OnePasswordState {
    OnePasswordState {
        unavailable: Some(OnePasswordError::Unavailable.to_string()),
        connected: false,
        last4: None,
        vaults: Vec::new(),
        secret_count: 0,
        secrets: Vec::new(),
        warnings: Vec::new(),
        error: None,
    }
}

fn disconnected_state() -> OnePasswordState {
    OnePasswordState {
        unavailable: None,
        connected: false,
        last4: None,
        vaults: Vec::new(),
        secret_count: 0,
        secrets: Vec::new(),
        warnings: Vec::new(),
        error: None,
    }
}

fn connected_state(last4: String, listing: &Listing) -> OnePasswordState {
    let Listing { vaults, error } = listing;

    OnePasswordState {
        unavailable: None,
        connected: true,
        last4: Some(last4),
        vaults: vaults.vaults.clone(),
        secret_count: u32::try_from(vaults.items.len()).unwrap_or(u32::MAX),
        secrets: vaults.summaries(),
        warnings: vaults.warnings.clone(),
        error: error.clone(),
    }
}
