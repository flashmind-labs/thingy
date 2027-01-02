//! Server-wide optional service API keys (search, voice, memory and media)
//! stored sealed in Postgres `server_settings`, overriding `config.toml` and hot-swapping live.

use crate::agent::direct::DirectService;
use crate::app::App;
use crate::{
    account::{credentials::ServerAuthOwner, user::User},
    protocol::{
        ApiError, MediaModelKind, ServerKeySource, ServerKeysStatus, ServerServiceKey,
        ServerServiceKeyStatus, SharedUse,
    },
    store::Store,
    tools::{
        media::{Service, Services},
        search::SearchTool,
    },
    voice::{
        VoiceConfig,
        stt::{ElevenLabsStt, MistralStt, RealtimeStt, Unavailable},
    },
};
use anyhow::{Context, Result};
use flashmind::{
    llm::{
        ElevenLabsProvider, MistralProvider,
        three_d::{ThreeDClient, ThreeDProvider},
    },
    types::LlmProvider,
};
use secrecy::{ExposeSecret, SecretString};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, PoisonError, RwLock},
};
use thingy_projects::credentials::last4;

const MAX_KEY_LEN: usize = 4096;

/// All configurable server service keys in display order.
pub const ALL_SERVER_KEYS: [ServerServiceKey; 11] = [
    ServerServiceKey::Firecrawl,
    ServerServiceKey::ElevenLabs,
    ServerServiceKey::Mistral,
    ServerServiceKey::OpenAi,
    ServerServiceKey::Google,
    ServerServiceKey::Fal,
    ServerServiceKey::Venice,
    ServerServiceKey::Kling,
    ServerServiceKey::Zai,
    ServerServiceKey::Meshy,
    ServerServiceKey::Xai,
];

/// Initial optional service keys read from `config.toml`.
#[derive(Default, Clone)]
pub struct ConfigServiceKeys {
    pub firecrawl: Option<SecretString>,
    pub elevenlabs: Option<SecretString>,
    pub mistral: Option<SecretString>,
    pub openai: Option<SecretString>,
    pub google: Option<SecretString>,
}

impl ConfigServiceKeys {
    fn get(&self, service: ServerServiceKey) -> Option<&SecretString> {
        match service {
            ServerServiceKey::Firecrawl => self.firecrawl.as_ref(),
            ServerServiceKey::ElevenLabs => self.elevenlabs.as_ref(),
            ServerServiceKey::Mistral => self.mistral.as_ref(),
            ServerServiceKey::OpenAi => self.openai.as_ref(),
            ServerServiceKey::Google => self.google.as_ref(),
            ServerServiceKey::Fal
            | ServerServiceKey::Venice
            | ServerServiceKey::Kling
            | ServerServiceKey::Zai
            | ServerServiceKey::Meshy
            | ServerServiceKey::Xai
            | ServerServiceKey::Unknown => None,
        }
    }
}

#[derive(Clone)]
struct ActiveKey {
    key: Option<SecretString>,
    source: ServerKeySource,
    config_present: bool,
}

/// Resolved startup keys and live runtime state for server service keys.
pub struct ServerKeysRuntime {
    entries: RwLock<HashMap<ServerServiceKey, ActiveKey>>,
    disabled_media: RwLock<HashSet<(Service, MediaModelKind)>>,
}

impl Default for ServerKeysRuntime {
    fn default() -> Self {
        Self::from_config(&ConfigServiceKeys::default())
    }
}

impl ServerKeysRuntime {
    /// Builds an in-memory runtime directly from `config` (used in tests and fallback paths).
    pub fn from_config(config: &ConfigServiceKeys) -> Self {
        let mut map = HashMap::new();

        for service in ALL_SERVER_KEYS {
            let key = config.get(service).cloned();
            let config_present = key.is_some();
            let source = if config_present {
                ServerKeySource::Config
            } else {
                ServerKeySource::None
            };
            map.insert(
                service,
                ActiveKey {
                    key,
                    source,
                    config_present,
                },
            );
        }

        Self {
            entries: RwLock::new(map),
            disabled_media: RwLock::new(HashSet::new()),
        }
    }

    /// Loads saved overrides from `store`, falling back to `config` unless explicitly disconnected.
    pub async fn load(
        store: &Store,
        credential_key: &crate::account::credentials::CredentialKey,
        config: &ConfigServiceKeys,
    ) -> Self {
        let mut map = HashMap::new();

        for service in ALL_SERVER_KEYS {
            let config_key = config.get(service).cloned();
            let config_present = config_key.is_some();
            let saved = match load_key(store, credential_key, service).await {
                Ok(saved) => saved,
                Err(error) => {
                    log::warn!(
                        "ignoring unreadable saved {} key: {error:#}",
                        service_name(service)
                    );
                    None
                }
            };
            let disabled = store
                .server_key_config_disabled(service)
                .await
                .unwrap_or(false);

            let (key, source) = match saved {
                Some(key) => (Some(key), ServerKeySource::Saved),
                None if disabled => (None, ServerKeySource::None),
                None => match config_key {
                    Some(key) => (Some(key), ServerKeySource::Config),
                    None => (None, ServerKeySource::None),
                },
            };
            map.insert(
                service,
                ActiveKey {
                    key,
                    source,
                    config_present,
                },
            );
        }

        let mut disabled_media = HashSet::new();
        for kind in [MediaModelKind::Image, MediaModelKind::Video] {
            if !store
                .provider_media_allowed(None, kind)
                .await
                .unwrap_or(true)
            {
                disabled_media.insert((Service::OpenRouter, kind));
            }

            for service in ALL_SERVER_KEYS {
                if let Some(media_service) = Service::from_key(service)
                    && media_service.supports_media_kind(kind)
                    && !store
                        .provider_media_allowed(Some(service), kind)
                        .await
                        .unwrap_or(true)
                {
                    disabled_media.insert((media_service, kind));
                }
            }
        }

        Self {
            entries: RwLock::new(map),
            disabled_media: RwLock::new(disabled_media),
        }
    }

    pub(crate) fn media_allowed(&self, service: Service, kind: MediaModelKind) -> bool {
        !self
            .disabled_media
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&(service, kind))
    }

    pub(crate) fn set_media_allowed(&self, service: Service, kind: MediaModelKind, allowed: bool) {
        let mut guard = self
            .disabled_media
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if allowed {
            guard.remove(&(service, kind));
        } else {
            guard.insert((service, kind));
        }
    }

    pub(crate) fn disabled_services(&self, kind: MediaModelKind) -> Vec<ServerServiceKey> {
        let guard = self
            .disabled_media
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        ALL_SERVER_KEYS
            .into_iter()
            .filter(|service| {
                Service::from_key(*service)
                    .is_some_and(|media_service| guard.contains(&(media_service, kind)))
            })
            .collect()
    }

    pub(crate) fn disabled_media(&self) -> HashSet<(Service, MediaModelKind)> {
        self.disabled_media
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn key(&self, service: ServerServiceKey) -> Option<SecretString> {
        self.entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&service)
            .and_then(|entry| entry.key.clone())
    }

    fn config_present(&self, service: ServerServiceKey) -> bool {
        self.entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&service)
            .is_some_and(|entry| entry.config_present)
    }

    fn set_active(
        &self,
        service: ServerServiceKey,
        key: Option<SecretString>,
        source: ServerKeySource,
    ) {
        let mut guard = self.entries.write().unwrap_or_else(PoisonError::into_inner);
        let config_present = guard
            .get(&service)
            .is_some_and(|entry| entry.config_present);
        guard.insert(
            service,
            ActiveKey {
                key,
                source,
                config_present,
            },
        );
    }

    fn statuses(&self) -> Vec<ServerServiceKeyStatus> {
        let guard = self.entries.read().unwrap_or_else(PoisonError::into_inner);

        ALL_SERVER_KEYS
            .into_iter()
            .map(|service| match guard.get(&service) {
                Some(entry) => ServerServiceKeyStatus {
                    service,
                    configured: entry.key.is_some(),
                    source: entry.source,
                    last4: entry
                        .key
                        .as_ref()
                        .map(|secret| last4(secret.expose_secret())),
                },
                None => ServerServiceKeyStatus {
                    service,
                    configured: false,
                    source: ServerKeySource::None,
                    last4: None,
                },
            })
            .collect()
    }
}

/// Builds live transcription through ElevenLabs when configured, else Mistral, else `Unavailable`.
pub fn build_realtime(
    elevenlabs_key: Option<&SecretString>,
    mistral: Option<&Arc<MistralProvider>>,
    voice: &VoiceConfig,
) -> Arc<dyn RealtimeStt> {
    if let Some(key) = elevenlabs_key {
        return Arc::new(ElevenLabsStt::new(
            key.clone(),
            voice.elevenlabs_realtime_model.clone(),
            voice.elevenlabs_silence_secs,
        ));
    }

    if let Some(mistral) = mistral {
        return Arc::new(MistralStt::new(
            mistral.clone(),
            voice.realtime_model.clone(),
        ));
    }

    Arc::new(Unavailable)
}

/// Builds the ElevenLabs speech provider when configured.
pub fn build_speaker(
    elevenlabs_key: Option<&SecretString>,
) -> Result<Option<Arc<dyn LlmProvider>>> {
    let Some(key) = elevenlabs_key else {
        return Ok(None);
    };
    let provider = ElevenLabsProvider::new(key.clone()).context("starting ElevenLabs speech")?;
    Ok(Some(Arc::new(provider)))
}

fn service_name(service: ServerServiceKey) -> &'static str {
    match service {
        ServerServiceKey::Firecrawl => "service:firecrawl",
        ServerServiceKey::ElevenLabs => "service:elevenlabs",
        ServerServiceKey::Mistral => "service:mistral",
        ServerServiceKey::OpenAi => "service:openai",
        ServerServiceKey::Google => "service:google",
        ServerServiceKey::Fal => "service:fal",
        ServerServiceKey::Venice => "service:venice",
        ServerServiceKey::Kling => "service:kling",
        ServerServiceKey::Zai => "service:zai",
        ServerServiceKey::Meshy => "service:meshy",
        ServerServiceKey::Xai => "service:xai",
        ServerServiceKey::Unknown => "service:unknown",
    }
}

async fn load_key(
    store: &Store,
    credential_key: &crate::account::credentials::CredentialKey,
    service: ServerServiceKey,
) -> Result<Option<SecretString>> {
    let Some(sealed) = store.server_key_sealed(service).await? else {
        return Ok(None);
    };
    let key = credential_key.open_server_auth(
        &ServerAuthOwner {
            provider: service_name(service),
        },
        &sealed,
    )?;
    Ok(Some(key))
}

async fn save_key(
    store: &Store,
    credential_key: &crate::account::credentials::CredentialKey,
    service: ServerServiceKey,
    api_key: &SecretString,
    by: &str,
) -> Result<()> {
    let sealed = credential_key.seal_server_auth(
        &ServerAuthOwner {
            provider: service_name(service),
        },
        api_key,
    )?;
    store
        .set_server_key_sealed(service, Some(&sealed), by)
        .await
}

/// `raw` without the space around it; an error the user can read when it is no key.
pub(crate) fn clean_key(raw: &SecretString) -> Result<SecretString, ApiError> {
    let trimmed = raw.expose_secret().trim();

    if trimmed.is_empty() {
        return Err(ApiError::bad_request("Paste the API key first."));
    }

    if trimmed.len() > MAX_KEY_LEN || trimmed.chars().any(char::is_whitespace) {
        return Err(ApiError::bad_request(
            "That does not look like an API key: it has spaces or is too long.",
        ));
    }

    Ok(SecretString::from(trimmed.to_owned()))
}

impl App {
    /// The services that make pictures and videos with the keys the server has now.
    /// None for a member they are not shared with.
    pub(crate) fn media_services(&self, user: &User) -> Services {
        let shared = user.may_use(SharedUse::Media);

        Services::new(|service: Service| match service.key() {
            _ if !shared => None,
            Some(key) => self.server_keys.key(key),
            None if service == Service::OpenRouter => self.provider_auth.as_ref()?.openrouter_key(),
            None => None,
        })
        .with_disabled(self.server_keys.disabled_media())
        .with_grok(self.grok_pictures(user.id()))
    }

    /// Meshy with the key the server has now, for the 3D model tools.
    pub(crate) fn meshy(&self, user: &User) -> Option<ThreeDClient> {
        if !user.may_use(SharedUse::Media) {
            return None;
        }

        let key = self.server_keys.key(ServerServiceKey::Meshy)?;

        match ThreeDClient::new(ThreeDProvider::Meshy, key) {
            Ok(client) => Some(client),
            Err(error) => {
                log::error!("could not start the Meshy client: {error:#}");
                None
            }
        }
    }

    /// Server key settings and access to video generation.
    pub async fn server_keys_status(&self, user: &User) -> Result<ServerKeysStatus> {
        let can_change = self.is_owner(user).await?;

        Ok(ServerKeysStatus {
            can_change,
            can_use_kling: user.may_use(SharedUse::Media)
                && self.server_keys.key(ServerServiceKey::Kling).is_some(),
            // Which keys the server has, and how they end, is the admin's to see.
            keys: match can_change {
                true => self.server_keys.statuses(),
                false => Vec::new(),
            },
        })
    }

    /// Saves or clears a server API key (owner only) and hot-swaps the backing provider live.
    pub async fn set_server_key(
        &self,
        user: &User,
        service: ServerServiceKey,
        api_key: Option<SecretString>,
    ) -> Result<ServerKeysStatus, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        if service == ServerServiceKey::Unknown {
            return Err(ApiError::bad_request("unknown server service key"));
        }

        match api_key {
            Some(raw) => {
                let key = clean_key(&raw)?;
                save_key(&self.store, &self.credential_key, service, &key, user.id()).await?;
                self.store
                    .set_server_key_config_disabled(service, false, user.id())
                    .await?;
                self.server_keys
                    .set_active(service, Some(key), ServerKeySource::Saved);
                log::info!("owner saved {} API key; user={user}", service_name(service));
            }
            None => {
                self.store
                    .set_server_key_sealed(service, None, user.id())
                    .await?;
                if self.server_keys.config_present(service) {
                    self.store
                        .set_server_key_config_disabled(service, true, user.id())
                        .await?;
                }
                self.server_keys
                    .set_active(service, None, ServerKeySource::None);
                log::info!(
                    "owner disconnected {} API key; user={user}",
                    service_name(service)
                );
            }
        }

        self.apply_server_key(service).await?;
        Ok(self.server_keys_status(user).await?)
    }

    /// Hot-swaps the live runtime component backed by `service`.
    async fn apply_server_key(&self, service: ServerServiceKey) -> Result<()> {
        let chat = DirectService::ALL
            .into_iter()
            .find(|chat| chat.key() == service);

        if let Some(chat) = chat
            && let Some(runtime) = &self.provider_auth
        {
            runtime.set_chat_key(chat, self.server_keys.key(service))?;
            self.catalog.clear();
        }

        match service {
            ServerServiceKey::Firecrawl => {
                let key = self.server_keys.key(ServerServiceKey::Firecrawl);
                let search = key
                    .as_ref()
                    .map(|k| SearchTool::new(k.expose_secret().to_owned()).map(Arc::new))
                    .transpose()?;
                *self
                    .tools
                    .search
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = search;
                *self
                    .tools
                    .firecrawl_key
                    .write()
                    .unwrap_or_else(PoisonError::into_inner) = key;
            }
            ServerServiceKey::ElevenLabs => {
                let elevenlabs = self.server_keys.key(ServerServiceKey::ElevenLabs);
                let speaker = build_speaker(elevenlabs.as_ref())?;
                self.voice.set_speaker(speaker);
                self.voice.set_scribe(elevenlabs.clone());
                self.rebuild_realtime();
                self.elevenlabs_credits.set_key(elevenlabs);
            }
            ServerServiceKey::Mistral => {
                let mistral_key = self.server_keys.key(ServerServiceKey::Mistral);
                let mistral = mistral_key.map(|k| Arc::new(MistralProvider::new(k)));
                self.voice
                    .set_mistral(mistral.map(|m| m as Arc<dyn LlmProvider>));
                self.rebuild_realtime();
            }
            ServerServiceKey::OpenAi => {
                let openai = self
                    .server_keys
                    .key(ServerServiceKey::OpenAi)
                    .map(|k| k.expose_secret().to_owned());
                self.apply_openai_embedder_key(openai).await?;
            }
            ServerServiceKey::Google => {
                let google = self.server_keys.key(ServerServiceKey::Google);
                self.apply_google_key(google).await?;
                self.catalog.clear();
            }
            // The media tools read these on every turn; clear cached media prices when fal or Venice changes.
            ServerServiceKey::Fal | ServerServiceKey::Venice => {
                self.catalog.clear();
            }
            ServerServiceKey::Kling
            | ServerServiceKey::Zai
            | ServerServiceKey::Meshy
            | ServerServiceKey::Xai
            | ServerServiceKey::Unknown => {}
        }

        Ok(())
    }
}
