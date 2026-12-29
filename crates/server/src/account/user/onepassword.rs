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
use std::time::{Duration, Instant};

/// Provider name in `user_integrations` for a user's 1Password Service Account token.
const PROVIDER: &str = "onepassword";
/// How long a listed 1Password vault metadata snapshot stays fresh before reloading.
const CACHE_TTL: Duration = Duration::from_secs(60);

pub(super) struct CachedOnePassword {
    loaded_at: Instant,
    snapshot: ListedVaults,
    last_error: Option<String>,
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

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_listed(&install, &mut cache, false)
            .await;

        Ok(state_from_cache(last4, cache.as_ref()))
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
            let mut cache = self.user_onepassword.lock().await;
            self.store
                .delete_integration(&self.key, PROVIDER)
                .await
                .map_err(internal("remove 1Password token"))?;
            *cache = None;
            log::info!("the user disconnected 1Password; user={self}");
            drop(cache);
            return self.onepassword_state().await;
        };

        let Some(install) = Install::find() else {
            return Err(ApiError::bad_request(
                OnePasswordError::Unavailable.to_string(),
            ));
        };

        let secret = SecretString::from(raw.clone());
        let snapshot = install
            .list(&secret)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        let last4 = key_last4(&raw);
        let vaults = snapshot.vaults.clone();
        let secret_count = u32::try_from(snapshot.items.len()).unwrap_or(u32::MAX);
        let secrets = snapshot.summaries();
        let warnings = snapshot.warnings.clone();

        let mut cache = self.user_onepassword.lock().await;
        self.store
            .save_integration(&self.key, &self.credential_key, PROVIDER, &secret, &last4)
            .await
            .map_err(internal("save 1Password token"))?;
        *cache = Some(CachedOnePassword {
            loaded_at: Instant::now(),
            snapshot,
            last_error: None,
        });
        log::info!(
            "the user connected 1Password ({} vault(s), {secret_count} secret(s)); user={self}",
            vaults.len()
        );

        Ok(OnePasswordState {
            unavailable: None,
            connected: true,
            last4: Some(last4),
            vaults,
            secret_count,
            secrets,
            warnings,
            error: None,
        })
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

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_listed(&install, &mut cache, true)
            .await;

        Ok(state_from_cache(last4, cache.as_ref()))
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

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_listed(&install, &mut cache, false)
            .await;

        cache
            .as_ref()
            .map(|entry| entry.snapshot.items.clone())
            .unwrap_or_default()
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

    async fn ensure_onepassword_listed(
        &self,
        install: &Install,
        cache: &mut Option<CachedOnePassword>,
        force: bool,
    ) {
        if !force
            && let Some(entry) = cache.as_ref()
            && entry.loaded_at.elapsed() < CACHE_TTL
        {
            return;
        }

        let token = match self
            .store
            .get_integration(&self.key, &self.credential_key, PROVIDER)
            .await
        {
            Ok(Some((token, _))) => token,
            Ok(None) => {
                *cache = None;
                return;
            }
            Err(error) => {
                log::warn!("onepassword: unable to read saved token: {error:#}; user={self}");
                return;
            }
        };

        match install.list(&token).await {
            Ok(snapshot) => {
                *cache = Some(CachedOnePassword {
                    loaded_at: Instant::now(),
                    snapshot,
                    last_error: None,
                });
            }
            Err(error) => {
                log::warn!("onepassword: failed to list items: {error}; user={self}");

                if let Some(entry) = cache.as_mut() {
                    entry.loaded_at = Instant::now();
                    entry.last_error = Some(error.to_string());
                } else {
                    *cache = Some(CachedOnePassword {
                        loaded_at: Instant::now(),
                        snapshot: ListedVaults {
                            vaults: Vec::new(),
                            items: Vec::new(),
                            warnings: Vec::new(),
                        },
                        last_error: Some(error.to_string()),
                    });
                }
            }
        }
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

fn state_from_cache(last4: String, cache: Option<&CachedOnePassword>) -> OnePasswordState {
    let (vaults, secret_count, secrets, warnings, error) = match cache {
        Some(entry) => (
            entry.snapshot.vaults.clone(),
            u32::try_from(entry.snapshot.items.len()).unwrap_or(u32::MAX),
            entry.snapshot.summaries(),
            entry.snapshot.warnings.clone(),
            entry.last_error.clone(),
        ),
        None => (Vec::new(), 0, Vec::new(), Vec::new(), None),
    };

    OnePasswordState {
        unavailable: None,
        connected: true,
        last4: Some(last4),
        vaults,
        secret_count,
        secrets,
        warnings,
        error,
    }
}
