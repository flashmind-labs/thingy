//! Per-user runtime memory backend selection, credential sealing, live provider cache,
//! and memory export, import and cross-backend migration.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use futures::FutureExt;
use iroh::EndpointId;
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

use crate::{
    app::clean_key,
    apps::internal,
    memory::{
        hindsight::HindsightMemoryProvider,
        honcho::{HonchoConfig, HonchoMemoryProvider, chunk_message_content, workspace_id_for},
        provider::{
            MemoryBackendError, MemoryBackendFailure, MemoryCapabilities, MemoryProvider,
            NativeMemoryProvider, UnsupportedMemoryOperation, match_key,
        },
    },
    protocol::{
        ApiError, ExportedMemory, MemoryBackendKind, MemoryBackendSettings, MemoryExport,
        MemoryImportReport, MemorySource, PortableMemoryScope, SetMemoryBackend,
    },
    read,
    store::{
        Fact, HONCHO_INTEGRATION_PROVIDER, HonchoTarget, MEMORY_CATEGORIES, MemoryBackendRow,
        MemoryKind, NodeRow, Origin, Scope, UNFILED, Validity, honcho_key_fingerprint,
        same_honcho_origin, validate_honcho_base_url, validate_honcho_max_cosine_distance,
        validate_honcho_timeout_ms, validate_honcho_workspace_prefix,
    },
};

use super::{User, apps::key_last4};

const MEMORY_EXPORT_VERSION: u32 = 1;
const MAX_PORTABLE_MEMORIES: usize = 10_000;
/// Caps exported memory text well below the 24 MiB msgpack wire frame limit (`MAX_FRAME`).
const MAX_EXPORT_BYTES: usize = 16 * 1024 * 1024;
const IMPORT_BATCH_SIZE: usize = 100;
const MAX_MEMORY_CHARS: usize = 4_000;
const MAX_IMPORTED_QUOTE_CHARS: usize = 200;

fn backend_api_error(error: anyhow::Error) -> ApiError {
    if let Some(unsupported) = error.downcast_ref::<UnsupportedMemoryOperation>() {
        return ApiError::bad_request(unsupported.to_string());
    }
    if let Some(backend) = error.downcast_ref::<MemoryBackendError>() {
        return ApiError::bad_request(backend.to_string());
    }
    ApiError::from(error)
}

struct PreparedImport {
    content: String,
    scope: Scope,
    category: Option<&'static str>,
    source: MemorySource,
    valid: Validity,
    origin: Option<Origin>,
    at: Option<DateTime<Utc>>,
    kind: Option<MemoryKind>,
    has_native_meta: bool,
}

impl User {
    fn default_memory_row(&self) -> MemoryBackendRow {
        read(&self.memory_defaults).default_row()
    }

    /// Custom Honcho URLs set by invited members on a shared server must use public `https://`
    /// addresses; the server admin and the server's configured default Honcho URL are exempt.
    /// A provider for this user's bank, when the operator runs Hindsight.
    fn hindsight_provider(&self) -> Result<HindsightMemoryProvider> {
        let server = read(&self.memory_defaults)
            .hindsight
            .clone()
            .ok_or_else(|| MemoryBackendError {
                backend: MemoryBackendKind::Hindsight,
                failure: MemoryBackendFailure::Rejected,
                message: "this server has no Hindsight server configured".to_owned(),
            })?;
        HindsightMemoryProvider::new(&server, &self.id, self.store.default_embedding_model())
    }

    fn requires_public_honcho_url(&self, base_url: &str) -> bool {
        self.is_member() && base_url != self.default_memory_row().honcho_base_url
    }

    async fn check_honcho_base_url_reach(&self, base_url: &str) -> Result<bool, ApiError> {
        if !self.requires_public_honcho_url(base_url) {
            return Ok(false);
        }

        let public = match reqwest::Url::parse(base_url) {
            Ok(url) => {
                url.scheme() == "https"
                    && crate::account::credentials::net::resolves_public(&url).await
            }
            Err(_) => false,
        };
        if !public {
            return Err(ApiError::bad_request(
                "on a shared server, custom Honcho URLs must use a public https:// address",
            ));
        }

        Ok(true)
    }

    /// Returns the last loaded capabilities without awaiting, defaulting to native before first load.
    pub(crate) fn cached_memory_capabilities(&self) -> MemoryCapabilities {
        self.user_memory_provider
            .last()
            .map_or(MemoryCapabilities::NATIVE, |provider| {
                provider.capabilities()
            })
    }

    /// Resolves the user's active [`MemoryProvider`], loading from Postgres on first access.
    /// Never falls back to [`NativeMemoryProvider`] when `Honcho` is configured and fails to load.
    pub async fn memory_provider(&self) -> Result<Arc<dyn MemoryProvider>> {
        let mut load_error: Option<anyhow::Error> = None;
        let cached = self
            .user_memory_provider
            .get(Duration::MAX, async {
                match self.load_memory_provider().await {
                    Ok(provider) => Some(provider),
                    Err(error) => {
                        load_error = Some(error);
                        None
                    }
                }
            })
            .await;

        if let Some(provider) = cached {
            return Ok(provider);
        }

        Err(load_error.unwrap_or_else(|| {
            MemoryBackendError::honcho("unable to initialize the configured memory backend").into()
        }))
    }

    /// Resolves the capabilities of the user's active memory backend.
    pub async fn memory_capabilities(&self) -> Result<MemoryCapabilities> {
        Ok(self.memory_provider().await?.capabilities())
    }

    /// Returns the user's configured backend kind even if external credentials are unreadable.
    pub async fn memory_backend_kind(&self) -> Result<MemoryBackendKind> {
        if let Some(provider) = self.user_memory_provider.last() {
            return Ok(provider.kind());
        }

        Ok(self
            .store
            .memory_backend(&self.key)
            .await?
            .map_or(MemoryBackendKind::Native, |row| row.backend))
    }

    /// Ensures the active backend supports the native entity/relation graph, returning a typed error otherwise.
    pub(crate) async fn require_entity_graph(&self, operation: &'static str) -> Result<()> {
        let provider = self.memory_provider().await?;
        if !provider.capabilities().entity_graph {
            return Err(UnsupportedMemoryOperation {
                backend: provider.kind(),
                operation,
            }
            .into());
        }

        Ok(())
    }

    async fn load_memory_provider(&self) -> Result<Arc<dyn MemoryProvider>> {
        let row = self
            .store
            .memory_backend(&self.key)
            .await?
            .unwrap_or_else(|| self.default_memory_row());

        match row.backend {
            MemoryBackendKind::Native => Ok(Arc::new(NativeMemoryProvider::new(
                self.store.clone(),
                self.key.clone(),
            ))),
            MemoryBackendKind::Honcho => {
                let saved = self
                    .store
                    .get_integration(&self.key, &self.credential_key, HONCHO_INTEGRATION_PROVIDER)
                    .await
                    .map_err(|_| {
                        MemoryBackendError::honcho_credentials(
                            "saved Honcho API key could not be decrypted; save a new Honcho API key",
                        )
                    })?;
                let Some((api_key, _)) = saved else {
                    return Err(MemoryBackendError::honcho_credentials(
                        "Honcho is selected as the memory backend, but no Honcho API key is saved",
                    )
                    .into());
                };
                let public_only = self.requires_public_honcho_url(&row.honcho_base_url);
                let config = HonchoConfig {
                    base_url: row.honcho_base_url,
                    workspace_id: workspace_id_for(&row.honcho_workspace_prefix, &self.id),
                    api_key,
                    save_messages: row.honcho_save_messages,
                    timeout_ms: row.honcho_timeout_ms,
                    max_cosine_distance: row.honcho_max_cosine_distance,
                    public_only,
                };
                let provider =
                    HonchoMemoryProvider::new(&config, self.store.default_embedding_model())?;
                Ok(Arc::new(provider))
            }
            MemoryBackendKind::Hindsight => Ok(Arc::new(self.hindsight_provider()?)),
            MemoryBackendKind::Unknown => {
                Err(MemoryBackendError::honcho("stored memory backend is unknown").into())
            }
        }
    }

    /// Reads the user's current memory backend configuration (never exposing the API key).
    pub async fn memory_backend_settings(&self) -> Result<MemoryBackendSettings, ApiError> {
        let row = self
            .store
            .memory_backend(&self.key)
            .await
            .map_err(internal("read memory backend settings"))?
            .unwrap_or_else(|| self.default_memory_row());
        let last4 = self
            .store
            .get_integration_last4(&self.key, HONCHO_INTEGRATION_PROVIDER)
            .await
            .map_err(internal("read Honcho integration status"))?;

        Ok(MemoryBackendSettings {
            backend: row.backend,
            honcho_base_url: row.honcho_base_url,
            honcho_workspace_prefix: row.honcho_workspace_prefix,
            honcho_save_messages: row.honcho_save_messages,
            honcho_timeout_ms: row.honcho_timeout_ms,
            honcho_max_cosine_distance: row.honcho_max_cosine_distance,
            honcho_has_key: last4.is_some(),
            honcho_key_last4: last4,
            hindsight_available: read(&self.memory_defaults).hindsight.is_some(),
        })
    }

    /// Updates the user's runtime memory backend or Honcho parameters.
    /// Verifies Honcho connectivity before activating `Honcho`; on failure, leaves active state unchanged.
    pub async fn set_memory_backend(
        &self,
        req: SetMemoryBackend,
    ) -> Result<MemoryBackendSettings, ApiError> {
        if req.backend == MemoryBackendKind::Unknown {
            return Err(ApiError::bad_request("unknown memory backend"));
        }

        if req.api_key.is_some() && req.clear_api_key {
            return Err(ApiError::bad_request(
                "cannot set and clear the Honcho API key in the same request",
            ));
        }

        if req.clear_api_key && req.backend == MemoryBackendKind::Honcho {
            return Err(ApiError::bad_request(
                "switch to the native memory backend before clearing the Honcho API key",
            ));
        }

        let Some(me) = self.me.upgrade() else {
            return Err(ApiError::bad_request("account is closing"));
        };

        self.memory_backend_owner
            .run(move |()| async move { me.apply_memory_backend(req).await }.boxed())
            .await
    }

    async fn apply_memory_backend(
        &self,
        req: SetMemoryBackend,
    ) -> Result<MemoryBackendSettings, ApiError> {
        let current = self
            .store
            .memory_backend(&self.key)
            .await
            .map_err(internal("read memory backend settings"))?
            .unwrap_or_else(|| self.default_memory_row());
        let previous_honcho_target = (current.backend == MemoryBackendKind::Honcho).then(|| {
            (
                current.honcho_base_url.clone(),
                workspace_id_for(&current.honcho_workspace_prefix, &self.id),
            )
        });

        let honcho_base_url = match &req.honcho_base_url {
            Some(url) => {
                let cleaned = validate_honcho_base_url(url)
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
                let _ = self.check_honcho_base_url_reach(&cleaned).await?;
                cleaned
            }
            None => current.honcho_base_url,
        };
        let honcho_workspace_prefix = match &req.honcho_workspace_prefix {
            Some(prefix) => validate_honcho_workspace_prefix(prefix)
                .map_err(|error| ApiError::bad_request(error.to_string()))?,
            None => current.honcho_workspace_prefix,
        };
        let honcho_timeout_ms = match req.honcho_timeout_ms {
            Some(timeout_ms) => validate_honcho_timeout_ms(timeout_ms)
                .map_err(|error| ApiError::bad_request(error.to_string()))?,
            None => current.honcho_timeout_ms,
        };
        let honcho_max_cosine_distance = match req.honcho_max_cosine_distance {
            Some(distance) => validate_honcho_max_cosine_distance(distance)
                .map_err(|error| ApiError::bad_request(error.to_string()))?,
            None => current.honcho_max_cosine_distance,
        };
        let honcho_save_messages = req
            .honcho_save_messages
            .unwrap_or(current.honcho_save_messages);

        let mut next_row = MemoryBackendRow {
            backend: req.backend,
            honcho_base_url,
            honcho_workspace_prefix,
            honcho_save_messages,
            honcho_timeout_ms,
            honcho_max_cosine_distance,
            honcho_targets: current.honcho_targets,
            hindsight_used: current.hindsight_used || req.backend == MemoryBackendKind::Hindsight,
        };
        let existing_saved_key = self
            .store
            .get_integration(&self.key, &self.credential_key, HONCHO_INTEGRATION_PROVIDER)
            .await
            .ok()
            .flatten()
            .map(|(k, _)| k);
        let prev_key_id = existing_saved_key
            .as_ref()
            .map(|k| honcho_key_fingerprint(k.expose_secret()))
            .unwrap_or_default();
        if let Some((prev_url, prev_ws)) = previous_honcho_target {
            next_row.record_target(&prev_url, &prev_ws, &prev_key_id);
        }

        let supplied_key = match &req.api_key {
            Some(raw) => Some(clean_key(&SecretString::from(raw.expose().to_owned()))?),
            None => None,
        };

        match req.backend {
            MemoryBackendKind::Honcho => {
                let active_key = match &supplied_key {
                    Some(key) => key.clone(),
                    None => {
                        let saved = self
                            .store
                            .get_integration(
                                &self.key,
                                &self.credential_key,
                                HONCHO_INTEGRATION_PROVIDER,
                            )
                            .await
                            .map_err(|_| {
                                ApiError::bad_request(
                                    "saved Honcho API key could not be decrypted; supply a new key",
                                )
                            })?;
                        let Some((saved_key, _)) = saved else {
                            return Err(ApiError::bad_request(
                                "a Honcho API key is required to enable the Honcho memory backend",
                            ));
                        };
                        saved_key
                    }
                };

                let public_only = self
                    .check_honcho_base_url_reach(&next_row.honcho_base_url)
                    .await?;
                let workspace_id = workspace_id_for(&next_row.honcho_workspace_prefix, &self.id);
                let config = HonchoConfig {
                    base_url: next_row.honcho_base_url.clone(),
                    workspace_id: workspace_id.clone(),
                    api_key: active_key,
                    save_messages: next_row.honcho_save_messages,
                    timeout_ms: next_row.honcho_timeout_ms,
                    max_cosine_distance: next_row.honcho_max_cosine_distance,
                    public_only,
                };
                let active_key_id = honcho_key_fingerprint(config.api_key.expose_secret());
                let provider =
                    HonchoMemoryProvider::new(&config, self.store.default_embedding_model())
                        .map_err(|error| ApiError::bad_request(error.to_string()))?;
                provider
                    .verify_connection()
                    .await
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
                next_row.record_target(
                    &next_row.honcho_base_url.clone(),
                    &workspace_id,
                    &active_key_id,
                );

                if let Some(new_key) = &supplied_key {
                    self.store
                        .save_integration(
                            &self.key,
                            &self.credential_key,
                            HONCHO_INTEGRATION_PROVIDER,
                            new_key,
                            &key_last4(new_key.expose_secret()),
                        )
                        .await
                        .map_err(internal("save Honcho API key"))?;
                }

                self.store
                    .save_memory_backend(&self.key, &next_row)
                    .await
                    .map_err(internal("save memory backend settings"))?;
                self.user_memory_provider.set(Arc::new(provider));
                log::info!(
                    "memory backend updated; user={} backend=honcho save_messages={}",
                    self.id,
                    next_row.honcho_save_messages
                );
            }
            MemoryBackendKind::Native | MemoryBackendKind::Hindsight => {
                let provider: Arc<dyn MemoryProvider> = match req.backend {
                    MemoryBackendKind::Hindsight => {
                        let provider = self.hindsight_provider().map_err(backend_api_error)?;
                        provider
                            .verify_connection()
                            .await
                            .map_err(backend_api_error)?;
                        Arc::new(provider)
                    }
                    _ => Arc::new(NativeMemoryProvider::new(
                        self.store.clone(),
                        self.key.clone(),
                    )),
                };

                if let Some(new_key) = &supplied_key {
                    self.store
                        .save_integration(
                            &self.key,
                            &self.credential_key,
                            HONCHO_INTEGRATION_PROVIDER,
                            new_key,
                            &key_last4(new_key.expose_secret()),
                        )
                        .await
                        .map_err(internal("save Honcho API key"))?;
                } else if req.clear_api_key {
                    self.store
                        .delete_integration(&self.key, HONCHO_INTEGRATION_PROVIDER)
                        .await
                        .map_err(internal("remove Honcho API key"))?;
                }

                self.store
                    .save_memory_backend(&self.key, &next_row)
                    .await
                    .map_err(internal("save memory backend settings"))?;
                self.user_memory_provider.set(provider);
                log::info!(
                    "memory backend updated; user={} backend={}",
                    self.id,
                    req.backend
                );
            }
            MemoryBackendKind::Unknown => {
                return Err(ApiError::bad_request("unknown memory backend"));
            }
        }

        self.changed("memories");
        self.memory_backend_settings().await
    }

    /// Wipes external Honcho workspace, sessions and conclusions if this account saved a Honcho key.
    /// Called before deleting a removed member's Postgres rows.
    pub(crate) async fn wipe_external_memories(&self) -> Result<()> {
        let Some(me) = self.me.upgrade() else {
            return Ok(());
        };

        self.memory_backend_owner
            .run(move |()| async move { me.wipe_external_memories_inner().await }.boxed())
            .await
    }

    async fn wipe_external_memories_inner(&self) -> Result<()> {
        let hindsight = self.wipe_hindsight().await;
        self.wipe_honcho().await?;
        hindsight
    }

    async fn wipe_hindsight(&self) -> Result<()> {
        let used = self
            .store
            .memory_backend(&self.key)
            .await?
            .is_some_and(|row| row.hindsight_used);

        if used {
            self.hindsight_provider()?.delete_account().await?;
            self.user_memory_provider.clear();
        }

        Ok(())
    }

    async fn wipe_honcho(&self) -> Result<()> {
        let saved = self
            .store
            .get_integration(&self.key, &self.credential_key, HONCHO_INTEGRATION_PROVIDER)
            .await
            .map_err(|_| {
                MemoryBackendError::honcho_credentials(
                    "saved Honcho API key could not be decrypted",
                )
            })?;
        let Some((api_key, _)) = saved else {
            return Ok(());
        };
        let saved_row = self.store.memory_backend(&self.key).await?;
        let mut row = saved_row
            .clone()
            .unwrap_or_else(|| self.default_memory_row());
        let active_key_id = honcho_key_fingerprint(api_key.expose_secret());
        let current_target = HonchoTarget {
            base_url: row.honcho_base_url.clone(),
            workspace_id: workspace_id_for(&row.honcho_workspace_prefix, &self.id),
            key_id: active_key_id.clone(),
        };

        // Always try the active/current Honcho target FIRST, then any historical targets
        // in reverse chronological order whose origin or key fingerprint matches `api_key`
        // (never sending a replaced API key to a different HTTP origin).
        let mut ordered = vec![current_target];
        for target in row.honcho_targets.iter().rev() {
            let same_target = ordered
                .iter()
                .any(|t| t.base_url == target.base_url && t.workspace_id == target.workspace_id);
            let may_authenticate = same_honcho_origin(&target.base_url, &row.honcho_base_url)
                || (!target.key_id.is_empty() && target.key_id == active_key_id);
            if !same_target && may_authenticate {
                ordered.push(target.clone());
            }
        }

        let mut remaining = Vec::new();
        let mut transient_err: Option<anyhow::Error> = None;
        let mut permanent_err: Option<anyhow::Error> = None;

        for target in ordered {
            let outcome: Result<()> = async {
                let public_only = self.requires_public_honcho_url(&target.base_url);
                if public_only {
                    let reachable_public = match reqwest::Url::parse(&target.base_url) {
                        Ok(url) => {
                            url.scheme() == "https"
                                && crate::account::credentials::net::resolves_public(&url).await
                        }
                        Err(_) => false,
                    };
                    if !reachable_public {
                        return Err(MemoryBackendError::honcho(
                            "custom Honcho URL does not resolve to a public https:// address",
                        )
                        .into());
                    }
                }
                let config = HonchoConfig {
                    base_url: target.base_url.clone(),
                    workspace_id: target.workspace_id.clone(),
                    api_key: api_key.clone(),
                    save_messages: row.honcho_save_messages,
                    timeout_ms: row.honcho_timeout_ms,
                    max_cosine_distance: row.honcho_max_cosine_distance,
                    public_only,
                };
                let provider =
                    HonchoMemoryProvider::new(&config, self.store.default_embedding_model())?;
                provider.delete_account().await
            }
            .await;

            if let Err(error) = outcome {
                remaining.push(target);
                let is_perm = error
                    .downcast_ref::<MemoryBackendError>()
                    .is_some_and(MemoryBackendError::is_permanent_for_wipe);
                if is_perm {
                    if permanent_err.is_none() {
                        permanent_err = Some(error);
                    }
                } else if transient_err.is_none() {
                    transient_err = Some(error);
                }
            }
        }

        if saved_row.is_some() && remaining != row.honcho_targets {
            row.honcho_targets = remaining;
            let _ = self.store.save_memory_backend(&self.key, &row).await;
        }
        self.user_memory_provider.clear();

        if let Some(error) = transient_err {
            return Err(error);
        }
        if let Some(error) = permanent_err {
            return Err(error);
        }
        Ok(())
    }

    /// Best-effort deletion of external Honcho sessions when chats are deleted locally,
    /// covering both the active Honcho workspace and any historical workspaces recorded in
    /// `honcho_targets` (whether Honcho or Native is currently active).
    pub(super) async fn forget_external_chat_sessions(&self, chats: &[Uuid]) {
        if chats.is_empty() {
            return;
        }
        self.forget_hindsight_chats(chats).await;

        let Ok(kind) = self.memory_backend_kind().await else {
            return;
        };
        let mut active_workspace: Option<(String, String)> = None;
        if kind == MemoryBackendKind::Honcho {
            if let Ok(Some(row)) = self.store.memory_backend(&self.key).await {
                active_workspace = Some((
                    row.honcho_base_url,
                    workspace_id_for(&row.honcho_workspace_prefix, &self.id),
                ));
            }
            if let Ok(provider) = self.memory_provider().await
                && provider.forget_chat_sessions(chats).await.is_err()
                && let Err(error) = provider.forget_chat_sessions(chats).await
            {
                log::warn!(
                    "unable to delete external memory sessions for deleted chats; user={} error={error:#}",
                    self.id
                );
            }
        }

        let Some(me) = self.me.upgrade() else {
            return;
        };
        let ids = chats.to_vec();
        tokio::spawn(async move {
            let Ok(Some((api_key, _))) = me
                .store
                .get_integration(&me.key, &me.credential_key, HONCHO_INTEGRATION_PROVIDER)
                .await
            else {
                return;
            };
            let Ok(Some(row)) = me.store.memory_backend(&me.key).await else {
                return;
            };
            if row.honcho_targets.is_empty() {
                return;
            }
            let active_key_id = honcho_key_fingerprint(api_key.expose_secret());
            for target in row.honcho_targets {
                if active_workspace
                    .as_ref()
                    .is_some_and(|(url, ws)| url == &target.base_url && ws == &target.workspace_id)
                {
                    continue;
                }
                let may_authenticate = same_honcho_origin(&target.base_url, &row.honcho_base_url)
                    || (!target.key_id.is_empty() && target.key_id == active_key_id);
                if !may_authenticate {
                    continue;
                }
                let public_only = me.requires_public_honcho_url(&target.base_url);
                let config = HonchoConfig {
                    base_url: target.base_url,
                    workspace_id: target.workspace_id,
                    api_key: api_key.clone(),
                    save_messages: row.honcho_save_messages,
                    timeout_ms: row.honcho_timeout_ms,
                    max_cosine_distance: row.honcho_max_cosine_distance,
                    public_only,
                };
                if let Ok(provider) =
                    HonchoMemoryProvider::new(&config, me.store.default_embedding_model())
                    && let Err(error) = provider.forget_chat_sessions(&ids).await
                {
                    log::warn!(
                        "unable to delete historical Honcho chat sessions; user={} error={error:#}",
                        me.id
                    );
                }
            }
        });
    }

    /// Deletes what Hindsight kept of `chats`, whichever backend is active now.
    async fn forget_hindsight_chats(&self, chats: &[Uuid]) {
        let used = matches!(
            self.store.memory_backend(&self.key).await,
            Ok(Some(row)) if row.hindsight_used
        );

        if !used {
            return;
        }

        let outcome = match self.hindsight_provider() {
            Ok(provider) => provider.forget_chat_sessions(chats).await,
            Err(error) => Err(error),
        };

        if let Err(error) = outcome {
            log::warn!(
                "unable to delete Hindsight memories of deleted chats; user={} error={error:#}",
                self.id
            );
        }
    }

    async fn provider_for_kind(
        &self,
        kind: MemoryBackendKind,
    ) -> Result<Arc<dyn MemoryProvider>, ApiError> {
        let active_kind = self
            .memory_backend_kind()
            .await
            .map_err(internal("read memory backend"))?;
        if kind == active_kind {
            return self.memory_provider().await.map_err(backend_api_error);
        }

        match kind {
            MemoryBackendKind::Native => Ok(Arc::new(NativeMemoryProvider::new(
                self.store.clone(),
                self.key.clone(),
            ))),
            MemoryBackendKind::Honcho => {
                let saved = self
                    .store
                    .get_integration(&self.key, &self.credential_key, HONCHO_INTEGRATION_PROVIDER)
                    .await
                    .map_err(|_| {
                        ApiError::bad_request(
                            "saved Honcho API key could not be decrypted; save a new Honcho API key",
                        )
                    })?;
                let Some((api_key, _)) = saved else {
                    return Err(ApiError::bad_request(
                        "no Honcho API key is saved for this account",
                    ));
                };
                let row = self
                    .store
                    .memory_backend(&self.key)
                    .await
                    .map_err(internal("read memory backend settings"))?
                    .unwrap_or_else(|| self.default_memory_row());
                let public_only = self
                    .check_honcho_base_url_reach(&row.honcho_base_url)
                    .await?;
                let config = HonchoConfig {
                    base_url: row.honcho_base_url,
                    workspace_id: workspace_id_for(&row.honcho_workspace_prefix, &self.id),
                    api_key,
                    save_messages: row.honcho_save_messages,
                    timeout_ms: row.honcho_timeout_ms,
                    max_cosine_distance: row.honcho_max_cosine_distance,
                    public_only,
                };
                let provider =
                    HonchoMemoryProvider::new(&config, self.store.default_embedding_model())
                        .map_err(|error| ApiError::bad_request(error.to_string()))?;
                Ok(Arc::new(provider))
            }
            MemoryBackendKind::Hindsight => Ok(Arc::new(
                self.hindsight_provider().map_err(backend_api_error)?,
            )),
            MemoryBackendKind::Unknown => Err(ApiError::bad_request("unknown memory backend")),
        }
    }

    async fn export_from_provider(
        &self,
        provider: &dyn MemoryProvider,
    ) -> Result<MemoryExport, ApiError> {
        let rows: Vec<_> = provider
            .list_rows()
            .await
            .map_err(backend_api_error)?
            .into_iter()
            .filter(|row| row.merged_into.is_none())
            .collect();
        if rows.len() > MAX_PORTABLE_MEMORIES {
            return Err(ApiError::bad_request(format!(
                "account exceeds {MAX_PORTABLE_MEMORIES} memories; remove unused memories before exporting or copying"
            )));
        }
        let total_bytes: usize = rows.iter().map(|row| row.content.len() + 128).sum();
        if total_bytes > MAX_EXPORT_BYTES {
            return Err(ApiError::bad_request(
                "memory export exceeds the 16 MiB transfer limit; remove unused memories before exporting",
            ));
        }
        let has_machines = rows
            .iter()
            .any(|row| matches!(row.scope, Scope::Machine(_)));
        let machine_names: HashMap<String, String> = if has_machines {
            self.nodes()
                .await
                .map_err(internal("read machines"))?
                .into_iter()
                .map(|node| (node.endpoint, node.name))
                .collect()
        } else {
            HashMap::new()
        };
        let has_categories = provider.capabilities().categories;
        let memories = rows
            .into_iter()
            .map(|row| {
                let scope = match row.scope {
                    Scope::User => PortableMemoryScope::User,
                    Scope::Machine(endpoint) => {
                        let id = endpoint.to_string();
                        PortableMemoryScope::Machine {
                            name: machine_names.get(&id).cloned(),
                            id,
                        }
                    }
                    Scope::Project(name) => PortableMemoryScope::Project { name },
                    Scope::Account(app) => PortableMemoryScope::Account { app },
                };
                let category = if !has_categories || row.category == UNFILED {
                    String::new()
                } else {
                    row.category
                };
                ExportedMemory {
                    content: row.content,
                    scope,
                    category,
                    source: Into::<&'static str>::into(row.source).to_owned(),
                    valid_from: row
                        .valid
                        .from
                        .map(|date| date.format("%Y-%m-%d").to_string()),
                    valid_until: row
                        .valid
                        .until
                        .map(|date| date.format("%Y-%m-%d").to_string()),
                    quote: row.origin.and_then(|origin| origin.quote),
                    at: Some(row.at.to_rfc3339_opts(SecondsFormat::Millis, true)),
                    kind: has_categories.then(|| row.kind.as_ref().to_owned()),
                }
            })
            .collect();

        Ok(MemoryExport {
            version: MEMORY_EXPORT_VERSION,
            backend: provider.kind(),
            exported_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            memories,
        })
    }

    /// Exports all active memories from the caller's current memory backend.
    pub async fn export_memories(&self) -> Result<MemoryExport, ApiError> {
        let provider = self.memory_provider().await.map_err(backend_api_error)?;
        self.export_from_provider(provider.as_ref()).await
    }

    /// Imports portable memories into the caller's current memory backend, deduplicating by scope and content.
    pub async fn import_memories(
        &self,
        memories: Vec<ExportedMemory>,
    ) -> Result<MemoryImportReport, ApiError> {
        self.import_into_active(memories).await
    }

    /// Copies all active memories from `source` into the caller's current memory backend.
    pub async fn copy_memories_from_backend(
        &self,
        source: MemoryBackendKind,
    ) -> Result<MemoryImportReport, ApiError> {
        if source == MemoryBackendKind::Unknown {
            return Err(ApiError::bad_request("unknown memory backend"));
        }

        let active = self.memory_provider().await.map_err(backend_api_error)?;
        if source == active.kind() {
            return Err(ApiError::bad_request(
                "source backend is already the active memory backend",
            ));
        }

        let source_provider = self.provider_for_kind(source).await?;
        let exported = self.export_from_provider(source_provider.as_ref()).await?;
        self.import_into_active(exported.memories).await
    }

    async fn import_into_active(
        &self,
        items: Vec<ExportedMemory>,
    ) -> Result<MemoryImportReport, ApiError> {
        if items.len() > MAX_PORTABLE_MEMORIES {
            return Err(ApiError::bad_request(format!(
                "cannot import more than {MAX_PORTABLE_MEMORIES} memories in one request"
            )));
        }

        if items.is_empty() {
            return Ok(MemoryImportReport {
                imported: 0,
                skipped_duplicates: 0,
                omitted_metadata: 0,
            });
        }

        let provider = self.memory_provider().await.map_err(backend_api_error)?;
        let caps = provider.capabilities();
        let today = self.today().await;

        let needs_nodes = items
            .iter()
            .any(|item| matches!(item.scope, PortableMemoryScope::Machine { .. }));
        let nodes: Vec<NodeRow> = if needs_nodes {
            self.nodes().await.map_err(internal("read machines"))?
        } else {
            Vec::new()
        };

        let mut omitted_metadata = 0u32;
        let mut prepared = Vec::with_capacity(items.len());
        for item in items {
            let trimmed = item.content.trim();
            if trimmed.is_empty() {
                return Err(ApiError::bad_request(
                    "imported memory content cannot be empty",
                ));
            }

            let scope = resolve_portable_scope(item.scope, &nodes)?;
            let source = parse_portable_source(&item.source)?;
            let valid =
                parse_portable_validity(item.valid_from.as_deref(), item.valid_until.as_deref())?;
            if !caps.temporal_validity && valid.ended(today) {
                // Skip expired temporary facts rather than turning them into permanent Honcho conclusions.
                omitted_metadata = omitted_metadata.saturating_add(1);
                continue;
            }
            let at = parse_portable_at(item.at.as_deref())?;
            let category = parse_portable_category(&item.category);
            let kind = parse_portable_kind(item.kind.as_deref());
            let quote = item
                .quote
                .as_deref()
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(|q| q.chars().take(MAX_IMPORTED_QUOTE_CHARS).collect::<String>());
            let origin = quote.clone().map(|q| Origin {
                reference: "import".to_owned(),
                quote: Some(q),
            });
            let has_native_meta = (category.is_some() && category != Some("General"))
                || valid.from.is_some()
                || valid.until.is_some()
                || origin.is_some()
                || at.is_some()
                || kind.is_some_and(|k| k != MemoryKind::Fact);

            let chunks = if trimmed.chars().count() > MAX_MEMORY_CHARS {
                chunk_message_content(trimmed, MAX_MEMORY_CHARS)
            } else {
                vec![trimmed.to_owned()]
            };

            for chunk in chunks {
                prepared.push(PreparedImport {
                    content: chunk,
                    scope: scope.clone(),
                    category,
                    source,
                    valid,
                    origin: origin.clone(),
                    at,
                    kind,
                    has_native_meta,
                });
            }
        }

        let existing = provider.list_rows().await.map_err(backend_api_error)?;
        let mut seen: HashSet<(Option<String>, String)> = existing
            .into_iter()
            .map(|row| (row.scope.stored(), match_key(&row.content)))
            .collect();

        let mut imported = 0u32;
        let mut skipped_duplicates = 0u32;
        let mut to_store = Vec::with_capacity(prepared.len());

        for entry in prepared {
            let key = (entry.scope.stored(), match_key(&entry.content));
            if !seen.insert(key) {
                skipped_duplicates = skipped_duplicates.saturating_add(1);
                continue;
            }

            if !caps.categories && entry.has_native_meta {
                omitted_metadata = omitted_metadata.saturating_add(1);
            }
            to_store.push(entry);
        }

        let mut ordered_speaks = Vec::new();
        if !caps.temporal_validity {
            // Honcho assigns one transaction `created_at = now()` per `POST /conclusions` batch
            // and breaks intra-batch ties by random conclusion ID. Sorting oldest-first preserves
            // chronological order across batches, and separating `Scope::User` `"speaks ..."`
            // facts into sequential single-item writes ensures `remembered_languages` always
            // observes the newest spoken-language preference first.
            let mut indexed: Vec<(usize, PreparedImport)> =
                to_store.into_iter().enumerate().collect();
            indexed.sort_by_key(|(idx, entry)| (entry.at, Reverse(*idx)));
            let mut bulk = Vec::with_capacity(indexed.len());
            for (_, entry) in indexed {
                if entry.scope == Scope::User
                    && crate::memory::memories::speaks_language(&entry.content)
                {
                    ordered_speaks.push(entry);
                } else {
                    bulk.push(entry);
                }
            }
            to_store = bulk;
        }

        let mut store_err: Option<ApiError> = None;
        for chunk in to_store.chunks(IMPORT_BATCH_SIZE) {
            let facts: Vec<Fact<'_>> = chunk
                .iter()
                .map(|entry| Fact {
                    content: &entry.content,
                    category: if caps.categories {
                        entry.category
                    } else {
                        None
                    },
                    source: entry.source,
                    valid: if caps.temporal_validity {
                        Some(entry.valid)
                    } else {
                        None
                    },
                    origin: entry.origin.clone(),
                    scope: Some(entry.scope.clone()),
                    at: entry.at,
                    kind: if caps.categories { entry.kind } else { None },
                    refs: Vec::new(),
                })
                .collect();

            match provider.store_facts_batch(facts).await {
                Ok(ids) => {
                    if caps.entity_graph {
                        for id in &ids {
                            self.queue_indexing(id);
                        }
                    }
                    imported =
                        imported.saturating_add(u32::try_from(ids.len()).unwrap_or(u32::MAX));
                }
                Err(error) => {
                    store_err = Some(backend_api_error(error));
                    break;
                }
            }
        }

        if store_err.is_none() {
            for entry in &ordered_speaks {
                let fact = Fact {
                    content: &entry.content,
                    category: None,
                    source: entry.source,
                    valid: None,
                    origin: entry.origin.clone(),
                    scope: Some(entry.scope.clone()),
                    at: entry.at,
                    kind: None,
                    refs: Vec::new(),
                };
                match provider.store_fact(fact).await {
                    Ok(_) => {
                        imported = imported.saturating_add(1);
                    }
                    Err(error) => {
                        store_err = Some(backend_api_error(error));
                        break;
                    }
                }
            }
        }

        if imported > 0 {
            self.changed("memories");
        }
        if let Some(err) = store_err {
            return Err(err);
        }

        Ok(MemoryImportReport {
            imported,
            skipped_duplicates,
            omitted_metadata,
        })
    }
}

fn resolve_portable_scope(
    scope: PortableMemoryScope,
    nodes: &[NodeRow],
) -> Result<Scope, ApiError> {
    match scope {
        PortableMemoryScope::User => Ok(Scope::User),
        PortableMemoryScope::Project { name } => {
            Scope::project(&name).map_err(|error| ApiError::bad_request(error.to_string()))
        }
        PortableMemoryScope::Account { app } => {
            Scope::account(&app).map_err(|error| ApiError::bad_request(error.to_string()))
        }
        PortableMemoryScope::Machine { id, name } => {
            if let Ok(endpoint) = id.trim().parse::<EndpointId>() {
                return Ok(Scope::Machine(endpoint));
            }
            if let Some(machine_name) = name.as_deref().map(str::trim).filter(|n| !n.is_empty())
                && let Some(endpoint) = nodes
                    .iter()
                    .find(|node| node.name.eq_ignore_ascii_case(machine_name))
                    .and_then(|node| node.endpoint.parse::<EndpointId>().ok())
            {
                return Ok(Scope::Machine(endpoint));
            }
            Err(ApiError::bad_request(format!(
                "invalid machine scope id '{id}'"
            )))
        }
    }
}

fn parse_portable_source(raw: &str) -> Result<MemorySource, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(MemorySource::User {});
    }
    trimmed
        .to_ascii_lowercase()
        .parse::<MemorySource>()
        .map_err(|_| ApiError::bad_request(format!("invalid memory source '{trimmed}'")))
}

fn parse_portable_category(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(UNFILED) {
        return None;
    }
    MEMORY_CATEGORIES
        .iter()
        .copied()
        .find(|candidate| candidate.eq_ignore_ascii_case(trimmed))
}

fn parse_portable_kind(raw: Option<&str>) -> Option<MemoryKind> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.to_ascii_lowercase().parse::<MemoryKind>().ok()
}

fn parse_portable_validity(from: Option<&str>, until: Option<&str>) -> Result<Validity, ApiError> {
    let parse_one = |label: &str, value: Option<&str>| -> Result<Option<NaiveDate>, ApiError> {
        let Some(trimmed) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
            .map(Some)
            .map_err(|_| {
                ApiError::bad_request(format!(
                    "invalid {label} date '{trimmed}' (expected YYYY-MM-DD)"
                ))
            })
    };
    let from = parse_one("valid_from", from)?;
    let until = parse_one("valid_until", until)?;
    if let (Some(f), Some(u)) = (from, until)
        && u < f
    {
        return Err(ApiError::bad_request(
            "valid_until cannot be earlier than valid_from",
        ));
    }
    Ok(Validity { from, until })
}

fn parse_portable_at(raw: Option<&str>) -> Result<Option<DateTime<Utc>>, ApiError> {
    let Some(trimmed) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| Some(dt.with_timezone(&Utc)))
        .map_err(|_| {
            ApiError::bad_request(format!(
                "invalid 'at' timestamp '{trimmed}' (expected RFC 3339)"
            ))
        })
}
