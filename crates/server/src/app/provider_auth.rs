//! Server-side OAuth management for ChatGPT plan usage and OpenRouter PKCE:
//! start, finish, disconnect, live hot-swap, and ChatGPT-only default model selection.

use super::App;
use crate::{
    account::user::User,
    agent::{
        auth::{
            PendingFlow, PendingFlows, Pkce,
            chatgpt::{self, ChatGptTokens},
            openrouter, random_state,
        },
        cache_session::SharedCacheSessions,
        decision::DecisionTool,
        provider::{CHATGPT_MODEL_PREFIX, MultiProvider},
    },
    memory::memories::embeddings::{EmbedderConfig, Embedders},
    protocol::{
        ApiError, ModelProviderAuth, OpenRouterAuthSource, ProviderAuthStart, ProviderAuthStatus,
    },
};
use anyhow::Result;
use flashmind::{
    llm::OpenRouterProvider,
    types::{LlmProvider, Model, Provider, ProviderPreferences},
};
use iroh::EndpointId;
use secrecy::{ExposeSecret, SecretString};
use std::{
    sync::{Arc, PoisonError, RwLock},
    time::{Duration, Instant},
};

const OAUTH_HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Runtime handles for live OAuth connect/disconnect on [`App`].
pub struct ProviderAuthRuntime {
    pub multi: Arc<MultiProvider>,
    pub openrouter_config_present: bool,
    openrouter_source: RwLock<OpenRouterAuthSource>,
    openrouter_key: RwLock<Option<SecretString>>,
    pub openrouter_routing: ProviderPreferences,
    pub server_endpoint_id: Option<EndpointId>,
    pub embedder_config: RwLock<EmbedderConfig>,
    pub decision_default_model: Option<String>,
    pub chatgpt_endpoints: chatgpt::Endpoints,
    pub openrouter_authorize_url: String,
    pub openrouter_exchange_url: String,
    pending: PendingFlows,
    chatgpt_default_model: RwLock<Option<Model>>,
    http: reqwest::Client,
}

impl ProviderAuthRuntime {
    pub fn new(
        multi: Arc<MultiProvider>,
        openrouter_config_present: bool,
        openrouter_routing: ProviderPreferences,
        server_endpoint_id: Option<EndpointId>,
        embedder_config: EmbedderConfig,
        decision_default_model: Option<String>,
    ) -> Self {
        let initial_source = if !multi.has_openrouter() {
            OpenRouterAuthSource::None
        } else if openrouter_config_present {
            OpenRouterAuthSource::Config
        } else {
            OpenRouterAuthSource::Oauth
        };
        Self::with_openrouter_state(
            multi,
            openrouter_config_present,
            initial_source,
            None,
            openrouter_routing,
            server_endpoint_id,
            embedder_config,
            decision_default_model,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_openrouter_state(
        multi: Arc<MultiProvider>,
        openrouter_config_present: bool,
        openrouter_source: OpenRouterAuthSource,
        openrouter_key: Option<SecretString>,
        openrouter_routing: ProviderPreferences,
        server_endpoint_id: Option<EndpointId>,
        embedder_config: EmbedderConfig,
        decision_default_model: Option<String>,
    ) -> Self {
        let http = thingy_proto::https::client()
            .timeout(OAUTH_HTTP_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            multi,
            openrouter_config_present,
            openrouter_source: RwLock::new(openrouter_source),
            openrouter_key: RwLock::new(openrouter_key),
            openrouter_routing,
            server_endpoint_id,
            embedder_config: RwLock::new(embedder_config),
            decision_default_model,
            chatgpt_endpoints: chatgpt::Endpoints::default(),
            openrouter_authorize_url: openrouter::AUTHORIZE_URL.to_owned(),
            openrouter_exchange_url: openrouter::EXCHANGE_URL.to_owned(),
            pending: PendingFlows::default(),
            chatgpt_default_model: RwLock::default(),
            http,
        }
    }

    /// Overrides upstream OAuth endpoints for integration tests.
    pub fn with_test_endpoints(
        mut self,
        chatgpt_endpoints: chatgpt::Endpoints,
        openrouter_authorize_url: String,
        openrouter_exchange_url: String,
    ) -> Self {
        self.chatgpt_endpoints = chatgpt_endpoints;
        self.openrouter_authorize_url = openrouter_authorize_url;
        self.openrouter_exchange_url = openrouter_exchange_url;
        self
    }

    pub(super) fn chatgpt_default_model(&self) -> Option<Model> {
        self.chatgpt_default_model
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_chatgpt_default_model(&self, model: Option<Model>) {
        *self
            .chatgpt_default_model
            .write()
            .unwrap_or_else(PoisonError::into_inner) = model;
    }
}

impl App {
    /// Whether this server is currently running with ChatGPT plan usage only
    /// (no OpenRouter provider connected).
    pub(super) fn chatgpt_only(&self) -> bool {
        self.provider_auth
            .as_ref()
            .is_some_and(|auth| auth.multi.has_chatgpt() && !auth.multi.has_openrouter())
    }

    /// The default ChatGPT model discovered from `/v1/models`, if any.
    pub(super) fn chatgpt_default_model(&self) -> Option<Model> {
        self.provider_auth
            .as_ref()
            .and_then(|auth| auth.chatgpt_default_model())
    }

    /// Populates `chatgpt_default_model` from the connected ChatGPT account's
    /// model list so unpicked jobs run on a real ChatGPT model when OpenRouter
    /// is not connected.
    pub async fn refresh_chatgpt_default_model(&self) {
        let Some(runtime) = &self.provider_auth else {
            return;
        };

        if !runtime.multi.has_chatgpt() {
            runtime.set_chatgpt_default_model(None);
            return;
        }

        let Some(models) = self.catalog.models(self, true).await else {
            return;
        };
        let first = models
            .iter()
            .find(|info| info.id.starts_with(CHATGPT_MODEL_PREFIX))
            .and_then(|info| info.id.parse::<Model>().ok());

        if let Some(model) = first {
            log::info!("ChatGPT default model set to {model}");
            runtime.set_chatgpt_default_model(Some(model));
        }
    }

    /// Connected status of ChatGPT plan usage and OpenRouter on this server.
    pub async fn provider_auth_status(&self, user: &User) -> Result<ProviderAuthStatus> {
        let can_change = self.is_owner(user).await?;

        let Some(runtime) = &self.provider_auth else {
            return Ok(ProviderAuthStatus {
                can_change,
                needs_setup: false,
                chatgpt_connected: false,
                chatgpt_email: None,
                chatgpt_plan: None,
                chatgpt_usage_url: chatgpt::USAGE_URL.to_owned(),
                openrouter_connected: true,
                openrouter_source: OpenRouterAuthSource::Config,
                embeddings_enabled: self.store.has_embedders(),
            });
        };

        let chatgpt_account = match runtime.multi.chatgpt_tokens() {
            Some(tokens) => Some(tokens.snapshot().await),
            None => None,
        };
        let chatgpt_connected = chatgpt_account.is_some();
        let openrouter_connected = runtime.multi.has_openrouter();
        let openrouter_source = if !openrouter_connected {
            OpenRouterAuthSource::None
        } else {
            *runtime
                .openrouter_source
                .read()
                .unwrap_or_else(PoisonError::into_inner)
        };

        Ok(ProviderAuthStatus {
            can_change,
            needs_setup: !chatgpt_connected && !openrouter_connected,
            chatgpt_connected,
            chatgpt_email: chatgpt_account.as_ref().and_then(|a| a.email.clone()),
            chatgpt_plan: chatgpt_account.as_ref().and_then(|a| a.plan_type.clone()),
            chatgpt_usage_url: chatgpt::USAGE_URL.to_owned(),
            openrouter_connected,
            openrouter_source,
            embeddings_enabled: self.store.has_embedders(),
        })
    }

    /// Starts an OAuth sign-in flow for `provider` using the desktop app's loopback `redirect_uri`.
    pub async fn start_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
        redirect_uri: &str,
    ) -> Result<ProviderAuthStart, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let Some(runtime) = &self.provider_auth else {
            return Err(ApiError::bad_request(
                "OAuth provider setup is not enabled on this server",
            ));
        };

        let pkce = Pkce::generate();
        let state = random_state();

        match provider {
            ModelProviderAuth::ChatGpt => {
                let host_id = self.store.ensure_chatgpt_host_id().await?;
                let existing = chatgpt::load_auth(&self.store, &self.credential_key)
                    .await
                    .ok()
                    .flatten();
                let nonce = random_state();
                let saved_client_id = existing.as_ref().map(|a| a.client_id.clone());
                let url = chatgpt::build_authorize_url(&chatgpt::AuthorizeParams {
                    authorize_url: &runtime.chatgpt_endpoints.authorize,
                    redirect_uri,
                    host_id: &host_id,
                    pkce: &pkce,
                    state: &state,
                    nonce: &nonce,
                    saved_client_id: saved_client_id.as_deref(),
                    id_token_hint: existing.as_ref().map(|a| a.id_token.expose_secret()),
                    login_hint: existing.as_ref().and_then(|a| a.email.as_deref()),
                })
                .map_err(|e| ApiError::bad_request(e.to_string()))?;

                runtime.pending.insert(
                    state.clone(),
                    PendingFlow::ChatGpt {
                        created_at: Instant::now(),
                        redirect_uri: redirect_uri.to_owned(),
                        verifier: pkce.verifier,
                        nonce,
                        saved_client_id,
                    },
                );

                Ok(ProviderAuthStart {
                    auth_url: url.into(),
                    state,
                })
            }
            ModelProviderAuth::OpenRouter => {
                let url = openrouter::build_authorize_url(
                    &runtime.openrouter_authorize_url,
                    Some(redirect_uri),
                    &pkce,
                    Some(&state),
                )
                .map_err(|e| ApiError::bad_request(e.to_string()))?;

                runtime.pending.insert(
                    state.clone(),
                    PendingFlow::OpenRouter {
                        created_at: Instant::now(),
                        verifier: pkce.verifier,
                    },
                );

                Ok(ProviderAuthStart {
                    auth_url: url.into(),
                    state,
                })
            }
            ModelProviderAuth::Unknown => Err(ApiError::bad_request("unknown model provider")),
        }
    }

    /// Finishes an OAuth sign-in flow and activates the provider live.
    pub async fn finish_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
        code: &str,
        state: &str,
        client_id: Option<&str>,
    ) -> Result<ProviderAuthStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let Some(runtime) = &self.provider_auth else {
            return Err(ApiError::bad_request(
                "OAuth provider setup is not enabled on this server",
            ));
        };

        let Some(flow) = runtime.pending.take(state) else {
            return Err(ApiError::bad_request(
                "Sign-in session expired or state did not match. Try connecting again.",
            ));
        };

        match (provider, flow) {
            (
                ModelProviderAuth::ChatGpt,
                PendingFlow::ChatGpt {
                    redirect_uri,
                    verifier,
                    nonce,
                    saved_client_id,
                    ..
                },
            ) => {
                let resolved_client_id = client_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or(saved_client_id.as_deref())
                    .ok_or_else(|| {
                        ApiError::bad_request("ChatGPT callback did not include a client_id")
                    })?;

                let auth = chatgpt::exchange_code(
                    &runtime.http,
                    &chatgpt::ExchangeParams {
                        endpoints: &runtime.chatgpt_endpoints,
                        client_id: resolved_client_id,
                        code,
                        verifier: &verifier,
                        redirect_uri: &redirect_uri,
                        expected_nonce: &nonce,
                    },
                )
                .await
                .map_err(|e| ApiError::bad_request(format!("ChatGPT sign-in failed: {e:#}")))?;

                chatgpt::save_auth(&self.store, &self.credential_key, &auth, user.id()).await?;
                let tokens = Arc::new(ChatGptTokens::with_endpoints(
                    auth,
                    self.store.clone(),
                    self.credential_key.clone(),
                    runtime.chatgpt_endpoints.clone(),
                ));
                runtime.multi.set_chatgpt(Some(tokens));
                self.catalog.clear().await;
                self.voice_catalog.clear().await;
                self.refresh_chatgpt_default_model().await;
                log::info!("owner connected ChatGPT plan usage; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            (ModelProviderAuth::OpenRouter, PendingFlow::OpenRouter { verifier, .. }) => {
                let api_key = openrouter::exchange_code(
                    &runtime.http,
                    &runtime.openrouter_exchange_url,
                    code,
                    &verifier,
                )
                .await
                .map_err(|e| ApiError::bad_request(format!("OpenRouter sign-in failed: {e:#}")))?;

                openrouter::save_key(&self.store, &self.credential_key, &api_key, user.id())
                    .await?;
                self.store
                    .set_openrouter_config_disabled(false, user.id())
                    .await?;
                *runtime
                    .openrouter_source
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = OpenRouterAuthSource::Oauth;
                *runtime
                    .openrouter_key
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = Some(api_key.clone());
                self.apply_openrouter_key(runtime, Some(api_key)).await?;
                log::info!("owner connected OpenRouter via OAuth; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            _ => Err(ApiError::bad_request(
                "Sign-in provider did not match the pending OAuth session.",
            )),
        }
    }

    /// Disconnects a ChatGPT or OpenRouter OAuth provider from this server.
    pub async fn disconnect_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
    ) -> Result<ProviderAuthStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let Some(runtime) = &self.provider_auth else {
            return Err(ApiError::bad_request(
                "OAuth provider setup is not enabled on this server",
            ));
        };

        match provider {
            ModelProviderAuth::ChatGpt => {
                if let Some(tokens) = runtime.multi.chatgpt_tokens() {
                    let (client_id, refresh_token) = tokens.revocation_material().await;
                    if let Err(error) = chatgpt::revoke_refresh_token(
                        &runtime.http,
                        &runtime.chatgpt_endpoints.discovery,
                        &client_id,
                        &refresh_token,
                    )
                    .await
                    {
                        log::warn!(
                            "ChatGPT refresh token revocation failed (continuing): {error:#}"
                        );
                    }
                }

                chatgpt::clear_auth(&self.store, user.id()).await?;
                runtime.multi.set_chatgpt(None);
                runtime.set_chatgpt_default_model(None);
                self.catalog.clear().await;
                self.voice_catalog.clear().await;
                log::info!("owner disconnected ChatGPT plan usage; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            ModelProviderAuth::OpenRouter => {
                openrouter::clear_key(&self.store, user.id()).await?;
                if runtime.openrouter_config_present {
                    self.store
                        .set_openrouter_config_disabled(true, user.id())
                        .await?;
                }

                *runtime
                    .openrouter_source
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = OpenRouterAuthSource::None;
                *runtime
                    .openrouter_key
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                self.apply_openrouter_key(runtime, None).await?;
                log::info!("owner disconnected OpenRouter; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            ModelProviderAuth::Unknown => Err(ApiError::bad_request("unknown model provider")),
        }
    }

    /// Hot-swaps OpenRouter provider, credits, Jev decision tool, and embeddings.
    async fn apply_openrouter_key(
        &self,
        runtime: &ProviderAuthRuntime,
        api_key: Option<SecretString>,
    ) -> Result<()> {
        let openrouter_provider: Option<Arc<dyn LlmProvider>> = api_key.as_ref().map(|key| {
            let base: Arc<dyn LlmProvider> = Arc::new(
                OpenRouterProvider::new(key.expose_secret().to_owned())
                    .with_provider_preferences(runtime.openrouter_routing.clone()),
            );
            match runtime.server_endpoint_id {
                Some(id) => Arc::new(SharedCacheSessions::new(base, &id)) as Arc<dyn LlmProvider>,
                None => base,
            }
        });
        runtime.multi.set_openrouter(openrouter_provider);
        self.credits.set_key(api_key.clone()).await;

        let new_decision = match &api_key {
            Some(key) => {
                let mut tool = DecisionTool::new(key.clone())?;
                if let Some(default_model) = runtime.decision_default_model.as_deref() {
                    tool = tool.with_default_model(default_model);
                }
                if let Some(saved) = self.store.decision_model().await?
                    && let Ok(parsed) = super::owner_models::openrouter_decision_model(&saved)
                {
                    tool.set_picked(Some(parsed));
                }
                Some(Arc::new(tool))
            }
            None => None,
        };
        *self
            .tools
            .decision
            .write()
            .unwrap_or_else(PoisonError::into_inner) = new_decision;

        let embedder_config = runtime
            .embedder_config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let embedders = Embedders::from_settings(
            &embedder_config,
            api_key.as_ref().map(|k| k.expose_secret()),
        )?;
        let embedders_enabled = !embedders.is_empty();
        self.store.set_embedders(embedders).await?;

        if embedders_enabled {
            // Reconcile and heal any memories stored while embeddings were off.
            for user in self.users() {
                let _ = user.reconcile_memory_space().await;
                let user_clone = user.clone();
                tokio::spawn(async move {
                    while let Ok(count) = user_clone.heal_memory_vectors(64).await {
                        if count == 0 {
                            break;
                        }
                    }
                });
            }
        }

        self.catalog.clear().await;
        self.voice_catalog.clear().await;
        Ok(())
    }

    /// Updates the direct OpenAI embedding key live and rebuilds memory embedders.
    pub(super) async fn apply_openai_embedder_key(&self, openai_key: Option<String>) -> Result<()> {
        let Some(runtime) = &self.provider_auth else {
            return Ok(());
        };

        let config = {
            let mut guard = runtime
                .embedder_config
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            guard.openai_key = openai_key;
            guard.clone()
        };
        let openrouter_key = runtime
            .openrouter_key
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let embedders =
            Embedders::from_settings(&config, openrouter_key.as_ref().map(|k| k.expose_secret()))?;
        let embedders_enabled = !embedders.is_empty();
        self.store.set_embedders(embedders).await?;

        if embedders_enabled {
            for user in self.users() {
                let _ = user.reconcile_memory_space().await;
                let user_clone = user.clone();
                tokio::spawn(async move {
                    while let Ok(count) = user_clone.heal_memory_vectors(64).await {
                        if count == 0 {
                            break;
                        }
                    }
                });
            }
        }

        Ok(())
    }

    /// Returns whether `model` can be served by the currently connected providers.
    pub(super) fn provider_supports(&self, model: &Model) -> bool {
        let Some(runtime) = &self.provider_auth else {
            return true;
        };
        match model.provider {
            Provider::OpenAi => runtime.multi.has_chatgpt(),
            _ => runtime.multi.has_openrouter(),
        }
    }
}
