//! The user's 1Password Service Account integration, stored sealed in
//! `user_integrations` and cached briefly in memory for the secrets proxy.

use super::{User, apps::key_last4};
use crate::{
    apps::{
        internal,
        onepassword::{Install, LoadedVaults, OnePasswordError},
    },
    protocol::{ApiError, OnePasswordState},
    store::{OpenedSecret, SecretRow},
};
use secrecy::{ExposeSecret, SecretString};
use std::time::{Duration, Instant};

/// Provider name in `user_integrations` for a user's 1Password Service Account token.
const PROVIDER: &str = "onepassword";
/// How long a loaded 1Password vault snapshot stays fresh before reloading.
const CACHE_TTL: Duration = Duration::from_secs(60);

pub(super) struct CachedOnePassword {
    loaded_at: Instant,
    snapshot: LoadedVaults,
    last_error: Option<String>,
}

impl User {
    /// Current state of the user's 1Password integration (never returns the token).
    pub async fn onepassword_state(&self) -> Result<OnePasswordState, ApiError> {
        let Some(install) = Install::find() else {
            return Ok(OnePasswordState {
                unavailable: Some(OnePasswordError::Unavailable.to_string()),
                connected: false,
                last4: None,
                vaults: Vec::new(),
                secret_count: 0,
                secrets: Vec::new(),
                warnings: Vec::new(),
                error: None,
            });
        };

        let last4 = self
            .store
            .get_integration_last4(&self.key, PROVIDER)
            .await
            .map_err(internal("read 1Password integration"))?;

        let Some(last4) = last4 else {
            return Ok(OnePasswordState {
                unavailable: None,
                connected: false,
                last4: None,
                vaults: Vec::new(),
                secret_count: 0,
                secrets: Vec::new(),
                warnings: Vec::new(),
                error: None,
            });
        };

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_loaded(&install, &mut cache, false)
            .await;

        let (vaults, secret_count, secrets, warnings, error) = match cache.as_ref() {
            Some(entry) => (
                entry.snapshot.vaults.clone(),
                u32::try_from(entry.snapshot.secrets.len()).unwrap_or(u32::MAX),
                entry.snapshot.summaries(),
                entry.snapshot.warnings.clone(),
                entry.last_error.clone(),
            ),
            None => (Vec::new(), 0, Vec::new(), Vec::new(), None),
        };

        Ok(OnePasswordState {
            unavailable: None,
            connected: true,
            last4: Some(last4),
            vaults,
            secret_count,
            secrets,
            warnings,
            error,
        })
    }

    /// Connects 1Password with a Service Account token after verifying it live,
    /// or disconnects when `token` is `None`.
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
            .load(&secret)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        let last4 = key_last4(&raw);
        let vaults = snapshot.vaults.clone();
        let secret_count = u32::try_from(snapshot.secrets.len()).unwrap_or(u32::MAX);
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

    /// Forces a fresh read of vaults and secrets from 1Password.
    pub async fn refresh_onepassword(&self) -> Result<OnePasswordState, ApiError> {
        let Some(install) = Install::find() else {
            return Ok(OnePasswordState {
                unavailable: Some(OnePasswordError::Unavailable.to_string()),
                connected: false,
                last4: None,
                vaults: Vec::new(),
                secret_count: 0,
                secrets: Vec::new(),
                warnings: Vec::new(),
                error: None,
            });
        };

        let last4 = self
            .store
            .get_integration_last4(&self.key, PROVIDER)
            .await
            .map_err(internal("read 1Password integration"))?;

        let Some(last4) = last4 else {
            return Ok(OnePasswordState {
                unavailable: None,
                connected: false,
                last4: None,
                vaults: Vec::new(),
                secret_count: 0,
                secrets: Vec::new(),
                warnings: Vec::new(),
                error: None,
            });
        };

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_loaded(&install, &mut cache, true)
            .await;

        let (vaults, secret_count, secrets, warnings, error) = match cache.as_ref() {
            Some(entry) => (
                entry.snapshot.vaults.clone(),
                u32::try_from(entry.snapshot.secrets.len()).unwrap_or(u32::MAX),
                entry.snapshot.summaries(),
                entry.snapshot.warnings.clone(),
                entry.last_error.clone(),
            ),
            None => (Vec::new(), 0, Vec::new(), Vec::new(), None),
        };

        Ok(OnePasswordState {
            unavailable: None,
            connected: true,
            last4: Some(last4),
            vaults,
            secret_count,
            secrets,
            warnings,
            error,
        })
    }

    /// Display rows for the user's 1Password secrets (empty when disconnected or unavailable).
    pub(super) async fn onepassword_secret_rows(&self) -> Vec<SecretRow> {
        let Some(install) = Install::find() else {
            return Vec::new();
        };

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_loaded(&install, &mut cache, false)
            .await;

        cache
            .as_ref()
            .map(|entry| {
                entry
                    .snapshot
                    .secrets
                    .iter()
                    .map(|s| s.row.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Opened secrets from 1Password for the secrets proxy (empty when disconnected or unavailable).
    pub(super) async fn onepassword_opened_secrets(&self) -> Vec<OpenedSecret> {
        let Some(install) = Install::find() else {
            return Vec::new();
        };

        let mut cache = self.user_onepassword.lock().await;
        self.ensure_onepassword_loaded(&install, &mut cache, false)
            .await;

        cache
            .as_ref()
            .map(|entry| {
                entry
                    .snapshot
                    .secrets
                    .iter()
                    .map(|s| OpenedSecret {
                        name: s.opened.name.clone(),
                        hosts: s.opened.hosts.clone(),
                        value: s.opened.value.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn ensure_onepassword_loaded(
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

        match install.load(&token).await {
            Ok(snapshot) => {
                *cache = Some(CachedOnePassword {
                    loaded_at: Instant::now(),
                    snapshot,
                    last_error: None,
                });
            }
            Err(error) => {
                log::warn!("onepassword: failed to load secrets: {error}; user={self}");

                if let Some(entry) = cache.as_mut() {
                    entry.loaded_at = Instant::now();
                    entry.last_error = Some(error.to_string());
                } else {
                    *cache = Some(CachedOnePassword {
                        loaded_at: Instant::now(),
                        snapshot: LoadedVaults {
                            vaults: Vec::new(),
                            secrets: Vec::new(),
                            warnings: Vec::new(),
                        },
                        last_error: Some(error.to_string()),
                    });
                }
            }
        }
    }
}
