//! Server-side OAuth management for ChatGPT plan usage, Grok subscriptions and OpenRouter
//! PKCE: start, finish, disconnect, live hot-swap, plan-only default model selection, and
//! whether chat models may run on OpenRouter.

use crate::app::App;
use crate::store::Seat;
use crate::{
    account::user::User,
    agent::{
        auth::{
            PendingFlow, PendingFlows, Pkce,
            chatgpt::{self, ChatGptTokens},
            grok::{self, GrokTokens},
            openrouter, random_state,
        },
        decision::{DecisionKeys, DecisionTool},
        direct::DirectService,
        provider::{MultiProvider, Plan},
    },
    memory::memories::embeddings::{EmbedderConfig, Embedders},
    protocol::{
        ApiError, MediaModelKind, ModelProviderAuth, OpenRouterAuthSource, ProviderAuthStart,
        ProviderAuthStatus, ServerServiceKey,
    },
    tools::{
        media::{GrokPictures, Service as MediaService},
        x_search::XSearchTool,
    },
};
use anyhow::Result;
use flashmind::{
    llm::OpenRouterProvider,
    types::{LlmProvider, Model, ProviderPreferences},
};
use secrecy::{ExposeSecret, SecretString};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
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
    pub embedder_config: RwLock<EmbedderConfig>,
    pub decision_default_model: Option<String>,
    pub chatgpt_endpoints: chatgpt::Endpoints,
    pub grok_endpoints: grok::Endpoints,
    pub openrouter_authorize_url: String,
    pub openrouter_exchange_url: String,
    /// Where each direct service's API is, when not at its own address.
    chat_urls: HashMap<DirectService, String>,
    pending: PendingFlows,
    /// The model unpicked jobs of each person on their own plan alone run on.
    plan_default_model: RwLock<HashMap<Seat, Model>>,
    http: reqwest::Client,
}

impl ProviderAuthRuntime {
    #[allow(clippy::too_many_arguments)]
    pub fn with_openrouter_state(
        multi: Arc<MultiProvider>,
        openrouter_config_present: bool,
        openrouter_source: OpenRouterAuthSource,
        openrouter_key: Option<SecretString>,
        openrouter_routing: ProviderPreferences,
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
            embedder_config: RwLock::new(embedder_config),
            decision_default_model,
            chatgpt_endpoints: chatgpt::Endpoints::default(),
            grok_endpoints: grok::Endpoints::default(),
            openrouter_authorize_url: openrouter::AUTHORIZE_URL.to_owned(),
            openrouter_exchange_url: openrouter::EXCHANGE_URL.to_owned(),
            chat_urls: HashMap::new(),
            pending: PendingFlows::default(),
            plan_default_model: RwLock::default(),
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

    /// Overrides xAI's addresses for integration tests.
    pub fn with_grok_endpoints(mut self, endpoints: grok::Endpoints) -> Self {
        self.grok_endpoints = endpoints;
        self
    }

    /// Overrides a direct service's API address for integration tests.
    pub fn with_chat_url(mut self, service: DirectService, url: String) -> Self {
        self.chat_urls.insert(service, url);
        self
    }

    /// Puts chats on `service` with `key`, or takes them off it when there is none.
    pub fn set_chat_key(&self, service: DirectService, key: Option<SecretString>) -> Result<()> {
        let url = self.chat_urls.get(&service).map(String::as_str);
        let url = url.unwrap_or_else(|| service.default_url());
        let provider = key.map(|key| service.connect(&key, url)).transpose()?;
        self.multi.set_direct(service, provider);
        Ok(())
    }

    fn plan_default_model(&self, seat: &Seat) -> Option<Model> {
        crate::read(&self.plan_default_model).get(seat).cloned()
    }

    pub(crate) fn openrouter_key(&self) -> Option<SecretString> {
        crate::read(&self.openrouter_key).clone()
    }

    fn embedder_config_mut(&self, change: impl FnOnce(&mut EmbedderConfig)) {
        change(&mut crate::write(&self.embedder_config));
    }

    fn set_plan_default_model(&self, seat: &Seat, model: Option<Model>) {
        let mut models = crate::write(&self.plan_default_model);

        match model {
            Some(model) => models.insert(seat.clone(), model),
            None => models.remove(seat),
        };
    }
}

impl App {
    /// Whether `user`'s chat models can only run on their own plan: OpenRouter is not
    /// connected, not shared with them, or the owner keeps chats off it.
    pub(crate) fn plan_only(&self, user: &str) -> bool {
        let seat = self.seat(user);

        self.provider_auth.as_ref().is_some_and(|auth| {
            auth.multi.has_any_plan(&seat) && !auth.multi.chats_on_openrouter(&seat)
        })
    }

    /// The default model of `user`'s own plan, discovered from its list, if any.
    pub(crate) fn plan_default_model(&self, user: &str) -> Option<Model> {
        self.provider_auth
            .as_ref()
            .and_then(|auth| auth.plan_default_model(&self.seat(user)))
    }

    /// Opens the saved sign-ins that serve did not, once at start: the members' ChatGPT and
    /// everyone's Grok. One that does not open is left out, and its owner connects again.
    pub async fn load_saved_plans(&self) -> Result<()> {
        let Some(runtime) = &self.provider_auth else {
            return Ok(());
        };
        let admin = self.store.access().admin().unwrap_or_default();

        if self.load_grok(runtime, &Seat::Admin).await {
            self.refresh_plan_default_model(&admin).await;
        }

        for member in self.store.members().await? {
            if member.removed_at.is_some() {
                continue;
            }

            let seat = Seat::Member(member.user_id.clone());
            let grok = self.load_grok(runtime, &seat).await;

            match chatgpt::load_auth(&self.store, &self.credential_key, &seat).await {
                Ok(Some(auth)) => {
                    let tokens = self.chatgpt_tokens(runtime, &seat, auth);
                    runtime.multi.set_chatgpt(&seat, Some(tokens));
                }
                Ok(None) if !grok => continue,
                Ok(None) => {}
                Err(error) => log::warn!(
                    "ignoring an unreadable ChatGPT sign-in: {error:#}; user={}",
                    member.user_id
                ),
            }

            self.refresh_plan_default_model(&member.user_id).await;
        }

        Ok(())
    }

    /// Puts `seat` on their saved Grok sign-in, if there is one that opens.
    async fn load_grok(&self, runtime: &ProviderAuthRuntime, seat: &Seat) -> bool {
        match grok::load_auth(&self.store, &self.credential_key, seat).await {
            Ok(Some(auth)) => {
                self.use_grok(runtime, seat, auth);
                true
            }
            Ok(None) => false,
            Err(error) => {
                log::warn!("ignoring an unreadable Grok sign-in: {error:#}");
                false
            }
        }
    }

    /// Search on X, for a person whose Grok plan is connected.
    pub(crate) fn x_search_tool(&self, user: &str) -> Option<XSearchTool> {
        let runtime = self.provider_runtime().ok()?;
        let tokens = runtime.multi.grok_tokens(&self.seat(user))?;
        let inference = &runtime.grok_endpoints.inference;

        Some(XSearchTool::new(runtime.http.clone(), inference, tokens))
    }

    /// Pictures on the Grok plan, for a person whose plan is connected.
    pub(crate) fn grok_pictures(&self, user: &str) -> Option<GrokPictures> {
        let runtime = self.provider_runtime().ok()?;
        let tokens = runtime.multi.grok_tokens(&self.seat(user))?;
        let inference = &runtime.grok_endpoints.inference;

        Some(GrokPictures::new(runtime.http.clone(), inference, tokens))
    }

    fn use_grok(&self, runtime: &ProviderAuthRuntime, seat: &Seat, auth: grok::StoredGrokAuth) {
        let tokens = Arc::new(GrokTokens::new(
            seat.clone(),
            auth,
            self.store.clone(),
            self.credential_key.clone(),
            runtime.grok_endpoints.clone(),
        ));
        runtime
            .multi
            .set_grok(seat, Some(tokens), &runtime.grok_endpoints.inference);
    }

    fn chatgpt_tokens(
        &self,
        runtime: &ProviderAuthRuntime,
        seat: &Seat,
        auth: chatgpt::StoredChatGptAuth,
    ) -> Arc<ChatGptTokens> {
        Arc::new(ChatGptTokens::with_endpoints(
            seat.clone(),
            auth,
            self.store.clone(),
            self.credential_key.clone(),
            runtime.chatgpt_endpoints.clone(),
        ))
    }

    /// Takes `user`'s plan sign-ins out of use, keeping what is saved.
    pub(crate) fn unload_plans(&self, user: &str) {
        if let Some(runtime) = &self.provider_auth {
            let seat = self.seat(user);
            runtime.multi.set_chatgpt(&seat, None);
            runtime
                .multi
                .set_grok(&seat, None, &runtime.grok_endpoints.inference);
            runtime.set_plan_default_model(&seat, None);
        }
    }

    /// [`Self::refresh_plan_default_model`] for the server's admin.
    pub async fn refresh_admin_plan_model(&self) {
        let admin = self.store.access().admin().unwrap_or_default();
        self.refresh_plan_default_model(&admin).await;
    }

    /// Picks the first model of `user`'s own plan, ChatGPT's before Grok's, so unpicked
    /// jobs run on a model they have when OpenRouter is not connected.
    pub async fn refresh_plan_default_model(&self, user: &str) {
        let Some(runtime) = &self.provider_auth else {
            return;
        };
        let seat = self.seat(user);

        if !runtime.multi.has_any_plan(&seat) {
            runtime.set_plan_default_model(&seat, None);
            return;
        }

        let Some(models) = self.catalog.models(self, user, true).await else {
            return;
        };
        let first = [Plan::ChatGpt, Plan::Grok].into_iter().find_map(|plan| {
            models
                .iter()
                .find(|info| info.id.starts_with(plan.model_prefix()))
                .and_then(|info| info.id.parse::<Model>().ok())
        });

        if let Some(model) = first {
            log::info!("plan default model set to {model}");
            runtime.set_plan_default_model(&seat, Some(model));
        }
    }

    /// Connected status of `user`'s own plans and the server's OpenRouter.
    pub async fn provider_auth_status(&self, user: &User) -> Result<ProviderAuthStatus> {
        let can_change = self.is_owner(user).await?;
        let seat = self.seat(user.id());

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
                embeddings_enabled: self.store.embeds_for(user.id()),
                openrouter_chat: None,
                direct_chat: None,
                direct_chat_off: None,
                openrouter_images: Some(
                    self.server_keys
                        .media_allowed(MediaService::OpenRouter, MediaModelKind::Image),
                ),
                openrouter_video: Some(
                    self.server_keys
                        .media_allowed(MediaService::OpenRouter, MediaModelKind::Video),
                ),
                images_off: Some(self.server_keys.disabled_services(MediaModelKind::Image)),
                video_off: Some(self.server_keys.disabled_services(MediaModelKind::Video)),
                can_connect_chatgpt: false,
                grok_connected: None,
                grok_email: None,
            });
        };

        let chatgpt_account = runtime
            .multi
            .chatgpt_tokens(&seat)
            .map(|tokens| tokens.snapshot());
        let chatgpt_connected = chatgpt_account.is_some();
        let grok = runtime.multi.grok_tokens(&seat);
        // A member runs on OpenRouter only while it is shared for chats.
        let openrouter_connected = match user.is_member() {
            true => runtime.multi.chats_on_openrouter(&seat),
            false => runtime.multi.has_openrouter(),
        };
        let openrouter_source = if !openrouter_connected {
            OpenRouterAuthSource::None
        } else {
            *crate::read(&runtime.openrouter_source)
        };

        Ok(ProviderAuthStatus {
            can_change,
            needs_setup: !chatgpt_connected && grok.is_none() && !openrouter_connected,
            chatgpt_connected,
            chatgpt_email: chatgpt_account.as_ref().and_then(|a| a.email.clone()),
            chatgpt_plan: chatgpt_account.as_ref().and_then(|a| a.plan_type.clone()),
            chatgpt_usage_url: chatgpt::USAGE_URL.to_owned(),
            openrouter_connected,
            openrouter_source,
            embeddings_enabled: self.store.embeds_for(user.id()),
            openrouter_chat: Some(runtime.multi.openrouter_chat()),
            direct_chat: Some(
                DirectService::ALL
                    .into_iter()
                    .filter(|service| runtime.multi.chats_on_direct(*service, &seat))
                    .map(DirectService::key)
                    .collect(),
            ),
            direct_chat_off: Some(
                DirectService::ALL
                    .into_iter()
                    .filter(|service| !runtime.multi.direct_chat_allowed(*service))
                    .map(DirectService::key)
                    .collect(),
            ),
            openrouter_images: Some(
                self.server_keys
                    .media_allowed(MediaService::OpenRouter, MediaModelKind::Image),
            ),
            openrouter_video: Some(
                self.server_keys
                    .media_allowed(MediaService::OpenRouter, MediaModelKind::Video),
            ),
            images_off: Some(self.server_keys.disabled_services(MediaModelKind::Image)),
            video_off: Some(self.server_keys.disabled_services(MediaModelKind::Video)),
            can_connect_chatgpt: true,
            grok_connected: Some(grok.is_some()),
            grok_email: grok.and_then(|tokens| tokens.email()),
        })
    }

    /// Everyone connects their own plans; the server's OpenRouter is the owner's.
    async fn check_provider_change(
        &self,
        user: &User,
        provider: ModelProviderAuth,
    ) -> Result<(), ApiError> {
        let own_plan = matches!(
            provider,
            ModelProviderAuth::ChatGpt | ModelProviderAuth::Grok
        );

        if own_plan || self.is_owner(user).await? {
            return Ok(());
        }

        Err(ApiError::Unauthorized {})
    }

    fn provider_runtime(&self) -> Result<&ProviderAuthRuntime, ApiError> {
        self.provider_auth.as_deref().ok_or_else(|| {
            ApiError::bad_request("OAuth provider setup is not enabled on this server")
        })
    }

    /// Starts an OAuth sign-in flow for `provider` using the desktop app's loopback
    /// `redirect_uri`. Grok's has no redirect: it answers a code to approve on xAI's page.
    pub async fn start_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
        redirect_uri: &str,
    ) -> Result<ProviderAuthStart, ApiError> {
        self.check_provider_change(user, provider).await?;
        let runtime = self.provider_runtime()?;

        let pkce = Pkce::generate();
        let state = random_state();

        match provider {
            ModelProviderAuth::ChatGpt => {
                let host_id = self.store.ensure_chatgpt_host_id().await?;
                let seat = self.seat(user.id());
                let existing = chatgpt::load_auth(&self.store, &self.credential_key, &seat)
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
                        seat,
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
                    user_code: None,
                })
            }
            ModelProviderAuth::Grok => {
                let code = grok::request_device_code(&runtime.http, &runtime.grok_endpoints)
                    .await
                    .map_err(|e| ApiError::bad_request(format!("Grok sign-in failed: {e:#}")))?;

                runtime.pending.insert(
                    state.clone(),
                    PendingFlow::Grok {
                        seat: self.seat(user.id()),
                        created_at: Instant::now(),
                        device_code: code.device_code,
                    },
                );

                Ok(ProviderAuthStart {
                    auth_url: code.verification_url,
                    state,
                    user_code: Some(code.user_code),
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
                    user_code: None,
                })
            }
            ModelProviderAuth::Unknown => Err(ApiError::bad_request("unknown model provider")),
        }
    }

    /// Finishes an OAuth sign-in flow and activates the provider live. A Grok sign-in not
    /// yet approved answers its status, not connected: the app asks again.
    pub async fn finish_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
        code: &str,
        state: &str,
        client_id: Option<&str>,
    ) -> Result<ProviderAuthStatus, ApiError> {
        self.check_provider_change(user, provider).await?;
        let runtime = self.provider_runtime()?;

        if provider == ModelProviderAuth::Grok {
            return self.finish_grok_auth(runtime, user, state).await;
        }

        let Some(flow) = runtime.pending.take(state) else {
            return Err(ApiError::bad_request(
                "Sign-in session expired or state did not match. Try connecting again.",
            ));
        };

        match (provider, flow) {
            (
                ModelProviderAuth::ChatGpt,
                PendingFlow::ChatGpt {
                    seat,
                    redirect_uri,
                    verifier,
                    nonce,
                    saved_client_id,
                    ..
                },
            ) if seat == self.seat(user.id()) => {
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

                chatgpt::save_auth(&self.store, &self.credential_key, &seat, &auth, user.id())
                    .await?;
                let tokens = self.chatgpt_tokens(runtime, &seat, auth);
                runtime.multi.set_chatgpt(&seat, Some(tokens));
                self.catalog.clear();
                self.voice_catalog.clear();
                self.refresh_plan_default_model(user.id()).await;
                log::info!("ChatGPT plan usage connected; user={user}");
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
                *crate::write(&runtime.openrouter_source) = OpenRouterAuthSource::Oauth;
                *crate::write(&runtime.openrouter_key) = Some(api_key.clone());
                self.apply_openrouter_key(runtime, Some(api_key)).await?;
                log::info!("owner connected OpenRouter via OAuth; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            _ => Err(ApiError::bad_request(
                "Sign-in provider did not match the pending OAuth session.",
            )),
        }
    }

    async fn finish_grok_auth(
        &self,
        runtime: &ProviderAuthRuntime,
        user: &User,
        state: &str,
    ) -> Result<ProviderAuthStatus, ApiError> {
        let seat = self.seat(user.id());
        let Some(device_code) = runtime.pending.grok_device_code(state, &seat) else {
            return Err(ApiError::bad_request(
                "Sign-in session expired or state did not match. Try connecting again.",
            ));
        };

        let polled = grok::poll_sign_in(&runtime.http, &runtime.grok_endpoints, &device_code).await;
        let auth = match polled {
            Ok(Some(auth)) => auth,
            Ok(None) => return Ok(self.provider_auth_status(user).await?),
            Err(error) => {
                runtime.pending.take(state);
                return Err(ApiError::bad_request(format!(
                    "Grok sign-in failed: {error:#}"
                )));
            }
        };

        runtime.pending.take(state);
        grok::save_auth(&self.store, &self.credential_key, &seat, &auth, user.id()).await?;
        self.use_grok(runtime, &seat, auth);
        self.catalog.clear();
        self.refresh_plan_default_model(user.id()).await;
        log::info!("Grok subscription connected; user={user}");
        Ok(self.provider_auth_status(user).await?)
    }

    /// Disconnects a ChatGPT, Grok or OpenRouter sign-in from this server.
    pub async fn disconnect_provider_auth(
        &self,
        user: &User,
        provider: ModelProviderAuth,
    ) -> Result<ProviderAuthStatus, ApiError> {
        self.check_provider_change(user, provider).await?;
        let runtime = self.provider_runtime()?;

        match provider {
            ModelProviderAuth::ChatGpt => {
                let seat = self.seat(user.id());

                if let Some(tokens) = runtime.multi.chatgpt_tokens(&seat) {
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

                chatgpt::clear_auth(&self.store, &seat, user.id()).await?;
                runtime.multi.set_chatgpt(&seat, None);
                runtime.set_plan_default_model(&seat, None);
                self.catalog.clear();
                self.voice_catalog.clear();
                self.refresh_plan_default_model(user.id()).await;
                log::info!("ChatGPT plan usage disconnected; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            ModelProviderAuth::Grok => {
                let seat = self.seat(user.id());

                if let Some(tokens) = runtime.multi.grok_tokens(&seat) {
                    let refresh_token = tokens.refresh_token().await;

                    if let Err(error) =
                        grok::revoke(&runtime.http, &runtime.grok_endpoints, &refresh_token).await
                    {
                        log::warn!("Grok token revocation failed (continuing): {error:#}");
                    }
                }

                self.store
                    .set_grok_auth_sealed(&seat, None, user.id())
                    .await?;
                runtime
                    .multi
                    .set_grok(&seat, None, &runtime.grok_endpoints.inference);
                runtime.set_plan_default_model(&seat, None);
                self.catalog.clear();
                self.refresh_plan_default_model(user.id()).await;
                log::info!("Grok subscription disconnected; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            ModelProviderAuth::OpenRouter => {
                openrouter::clear_key(&self.store, user.id()).await?;
                if runtime.openrouter_config_present {
                    self.store
                        .set_openrouter_config_disabled(true, user.id())
                        .await?;
                }

                *crate::write(&runtime.openrouter_source) = OpenRouterAuthSource::None;
                *crate::write(&runtime.openrouter_key) = None;
                self.apply_openrouter_key(runtime, None).await?;
                log::info!("owner disconnected OpenRouter; user={user}");
                Ok(self.provider_auth_status(user).await?)
            }
            ModelProviderAuth::Unknown => Err(ApiError::bad_request("unknown model provider")),
        }
    }

    /// Hot-swaps the OpenRouter provider and credits, and what decisions and embeddings
    /// run on. `runtime.openrouter_key` already holds `api_key`.
    async fn apply_openrouter_key(
        &self,
        runtime: &ProviderAuthRuntime,
        api_key: Option<SecretString>,
    ) -> Result<()> {
        let openrouter_provider: Option<Arc<dyn LlmProvider>> = api_key.as_ref().map(|key| {
            Arc::new(
                OpenRouterProvider::new(key.expose_secret().to_owned())
                    .with_provider_preferences(runtime.openrouter_routing.clone()),
            ) as Arc<dyn LlmProvider>
        });
        runtime.multi.set_openrouter(openrouter_provider);
        self.credits.set_key(api_key.clone());

        self.rebuild_decision(runtime).await?;
        self.rebuild_embedders(runtime).await?;
        self.catalog.clear();
        self.voice_catalog.clear();
        Ok(())
    }

    /// Builds the decision tool again from the keys connected now, with the owner's pick.
    async fn rebuild_decision(&self, runtime: &ProviderAuthRuntime) -> Result<()> {
        let keys = DecisionKeys {
            openrouter: runtime.openrouter_key(),
            google: self.server_keys.key(ServerServiceKey::Google),
        };
        let tool = DecisionTool::connect(&keys, runtime.decision_default_model.as_deref())?;

        if let Some(tool) = &tool
            && let Some(saved) = self.store.decision_model().await?
        {
            tool.set_picked(saved.parse().ok());
        }

        *crate::write(&self.tools.decision) = tool.map(Arc::new);
        Ok(())
    }

    /// Builds the embedders again from the keys connected now, and moves or heals the
    /// memories they change.
    async fn rebuild_embedders(&self, runtime: &ProviderAuthRuntime) -> Result<()> {
        let config = crate::read(&runtime.embedder_config).clone();
        let openrouter_key = runtime.openrouter_key();
        let embedders =
            Embedders::from_settings(&config, openrouter_key.as_ref().map(|k| k.expose_secret()))?;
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

        Ok(())
    }

    /// Updates the direct OpenAI embedding key live and rebuilds memory embedders.
    pub(crate) async fn apply_openai_embedder_key(&self, openai_key: Option<String>) -> Result<()> {
        let Some(runtime) = &self.provider_auth else {
            return Ok(());
        };

        runtime.embedder_config_mut(|config| config.openai_key = openai_key);
        self.rebuild_embedders(runtime).await
    }

    /// Updates the Google key live: decisions and Gemini embeddings run on it.
    pub(crate) async fn apply_google_key(&self, google_key: Option<SecretString>) -> Result<()> {
        let Some(runtime) = &self.provider_auth else {
            return Ok(());
        };

        runtime.embedder_config_mut(|config| config.google_key = google_key);
        self.rebuild_decision(runtime).await?;
        self.rebuild_embedders(runtime).await
    }

    /// The owner lets chat models run on OpenRouter, or keeps them off it. Turning it
    /// off needs ChatGPT, or nothing could answer.
    pub async fn set_openrouter_chat(
        &self,
        user: &User,
        allowed: bool,
    ) -> Result<ProviderAuthStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let runtime = self.provider_runtime()?;

        if !allowed && !runtime.multi.has_any_plan(&Seat::Admin) {
            return Err(ApiError::bad_request(
                "Connect ChatGPT or Grok first: without OpenRouter nothing else can answer chats.",
            ));
        }

        self.store.set_openrouter_chat(allowed, user.id()).await?;
        runtime.multi.set_openrouter_chat(allowed);
        self.catalog.clear();
        self.refresh_plan_default_model(user.id()).await;
        log::info!("owner changed OpenRouter for chat; user={user} allowed={allowed}");
        Ok(self.provider_auth_status(user).await?)
    }

    /// The owner lets chats run on a direct service, or keeps them off it. Its key still
    /// serves its other uses.
    pub async fn set_direct_chat(
        &self,
        user: &User,
        service: ServerServiceKey,
        allowed: bool,
    ) -> Result<ProviderAuthStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let runtime = self.provider_runtime()?;
        let direct = DirectService::ALL
            .into_iter()
            .find(|direct| direct.key() == service)
            .ok_or_else(|| ApiError::bad_request("that service has no chat models"))?;

        self.store
            .set_direct_chat(direct, allowed, user.id())
            .await?;
        runtime.multi.set_direct_chat(direct, allowed);
        self.catalog.clear();
        log::info!(
            "owner changed a service for chat; user={user} service={} allowed={allowed}",
            direct.name()
        );
        Ok(self.provider_auth_status(user).await?)
    }

    /// The owner lets picture or video generation run on OpenRouter (`service` is `None`) or a
    /// service key (`service` is `Some`), or keeps it off that provider.
    pub async fn set_provider_media(
        &self,
        user: &User,
        service: Option<ServerServiceKey>,
        kind: MediaModelKind,
        allowed: bool,
    ) -> Result<ProviderAuthStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        if !matches!(kind, MediaModelKind::Image | MediaModelKind::Video) {
            return Err(ApiError::bad_request("unknown media kind"));
        }

        let media_service = match service {
            None => MediaService::OpenRouter,
            Some(key) => MediaService::from_key(key)
                .ok_or_else(|| ApiError::bad_request("that service does not generate media"))?,
        };

        if !media_service.supports_media_kind(kind) {
            return Err(ApiError::bad_request(
                "that service does not support this media kind",
            ));
        }

        self.store
            .set_provider_media_allowed(service, kind, allowed, user.id())
            .await?;
        self.server_keys
            .set_media_allowed(media_service, kind, allowed);
        self.catalog.clear();
        log::info!(
            "owner changed provider media; user={user} service={} kind={kind:?} allowed={allowed}",
            media_service.name()
        );
        Ok(self.provider_auth_status(user).await?)
    }

    /// Whether `model` can run for `user` on the providers connected now.
    pub(crate) fn provider_supports(&self, user: &str, model: &Model) -> bool {
        let Some(runtime) = &self.provider_auth else {
            return true;
        };
        let seat = self.seat(user);

        if let Some(service) = DirectService::of(model) {
            return runtime.multi.chats_on_direct(service, &seat);
        }

        match Plan::of(model) {
            Some(plan) => runtime.multi.has_plan(plan, &seat),
            None => runtime.multi.chats_on_openrouter(&seat),
        }
    }
}
