//! The services that make media, and the models each uses when a call names none.

use crate::{protocol::ServerServiceKey, voice::GEORGE};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use flashmind::{
    llm::{
        KlingProvider, MistralProvider, OpenAiCompatProfile, OpenAiProvider, OpenRouterProvider,
        elevenlabs::ElevenLabsProvider,
        image_edit::{ImageEditBackend, ImageEditProvider},
        openrouter::VideoPriceQuery,
    },
    types::{LlmProvider, Provider, ProviderRegistry, VideoGenRequest},
};
use rust_decimal::Decimal;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

/// What a call makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Making {
    Picture,
    /// A picture from others.
    Edit,
    Video,
    /// A video that starts from a picture.
    VideoFromPicture,
    /// A video with a last frame or pictures that guide its look.
    VideoFromPictures,
    /// Text read aloud.
    Speech,
}

/// Which voices OpenRouter's speech models have, which its API lists apart from flashmind.
#[async_trait]
pub(crate) trait VoiceList: Send + Sync {
    /// The voice ids of `model`, none when it is not listed.
    async fn voices(&self, model: &str) -> Vec<String>;
}

/// A service, by the name model IDs start with; earlier ones are used first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, strum::EnumIter, strum::EnumString, strum::AsRefStr,
)]
#[strum(serialize_all = "lowercase")]
pub(crate) enum Service {
    OpenRouter,
    OpenAi,
    Google,
    Fal,
    Venice,
    Kling,
    Zai,
    ElevenLabs,
    Mistral,
}

impl Service {
    /// The setting its key is kept under; OpenRouter's is the chat models' own.
    pub(crate) fn key(self) -> Option<ServerServiceKey> {
        Some(match self {
            Self::OpenRouter => return None,
            Self::OpenAi => ServerServiceKey::OpenAi,
            Self::Google => ServerServiceKey::Google,
            Self::Fal => ServerServiceKey::Fal,
            Self::Venice => ServerServiceKey::Venice,
            Self::Kling => ServerServiceKey::Kling,
            Self::Zai => ServerServiceKey::Zai,
            Self::ElevenLabs => ServerServiceKey::ElevenLabs,
            Self::Mistral => ServerServiceKey::Mistral,
        })
    }

    /// What the user knows it as.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::OpenAi => "OpenAI",
            Self::Google => "Google AI",
            Self::Fal => "fal",
            Self::Venice => "Venice",
            Self::Kling => "Kling",
            Self::Zai => "Z.ai",
            Self::ElevenLabs => "ElevenLabs",
            Self::Mistral => "Mistral",
        }
    }

    fn makes(self, making: Making) -> bool {
        let only_speaks = matches!(self, Self::ElevenLabs | Self::Mistral);

        match making {
            Making::Speech => only_speaks || matches!(self, Self::OpenRouter | Self::OpenAi),
            _ => !only_speaks,
        }
    }

    /// The voice its default speech model speaks with.
    pub(super) fn default_voice(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some("george"),
            Self::ElevenLabs => Some(GEORGE),
            _ => None,
        }
    }

    /// The model for a call that names none, or `None` where the service makes no such thing
    /// or has no model known to work.
    pub(super) fn default_model(self, making: Making) -> Option<&'static str> {
        match (self, making) {
            (Self::OpenRouter, Making::Picture | Making::Edit) => {
                Some("google/gemini-nano-banana-3")
            }
            (Self::OpenRouter, Making::Speech) => Some("elevenlabs/eleven-v4-turbo"),
            (Self::ElevenLabs, Making::Speech) => Some("eleven_v4_turbo"),
            (Self::Mistral, Making::Speech) => Some("voxtral-mini-tts-3-0"),
            (Self::Google, Making::Speech) => None,
            (Self::OpenRouter, _) => Some("google/veo-3.1-fast"),
            (Self::OpenAi, Making::Picture | Making::Edit) => Some("gpt-image-2.6-flare"),
            (Self::Google, Making::Picture | Making::Edit) => Some("gemini-nano-banana-3"),
            (Self::Google, _) => Some("gemini-omni-1.2-flash"),
            (Self::Fal, Making::Picture) => Some("fal-ai/flux-2"),
            (Self::Fal, Making::Edit) => Some("fal-ai/flux-2/edit"),
            (Self::Fal, Making::Video) => Some("fal-ai/veo3.1/lite"),
            (Self::Fal, Making::VideoFromPicture) => Some("fal-ai/veo3.1/lite/image-to-video"),
            (Self::Venice, Making::Picture) => Some("flux-3-1-image-fast"),
            (Self::Venice, Making::Edit) => Some("flux-3-1-image-fast-edit"),
            (Self::Venice, Making::Video) => Some("wan-3-0-text-to-video"),
            (Self::Venice, Making::VideoFromPicture) => Some("wan-3-0-image-to-video"),
            (
                Self::Kling,
                Making::Picture
                | Making::Edit
                | Making::Video
                | Making::VideoFromPicture
                | Making::VideoFromPictures,
            ) => Some("kling-4.0"),
            (Self::Zai, Making::Picture) => Some("glm-image"),
            (
                Self::OpenAi
                | Self::Fal
                | Self::Venice
                | Self::Kling
                | Self::Zai
                | Self::ElevenLabs
                | Self::Mistral,
                _,
            ) => None,
        }
    }

    /// Why it would refuse `request`, known before the user is asked to allow it.
    pub(super) fn refuses(self, request: &VideoGenRequest) -> Option<&'static str> {
        match self {
            Self::Google if request.generate_audio == Some(false) => {
                Some("Google AI videos always have sound: leave `sound` out.")
            }
            Self::Venice if request.duration.is_none() => {
                Some("Venice needs a length: give `seconds`.")
            }
            _ => None,
        }
    }

    fn client(self, key: &SecretString) -> Result<Arc<dyn LlmProvider>> {
        let key = key.expose_secret();
        let compatible = |profile: OpenAiCompatProfile| -> Result<Arc<dyn LlmProvider>> {
            let url = profile.default_url().context("no address for it")?;
            let client = OpenAiProvider::builder(url)
                .profile(profile)
                .provider(Provider::Custom(self.as_ref().to_owned()))
                .api_key(key)
                .build()?;
            Ok(Arc::new(client))
        };
        let native = |backend| -> Result<Arc<dyn LlmProvider>> {
            let client = ImageEditProvider::new(backend, key.to_owned(), None, Default::default())?;
            Ok(Arc::new(client))
        };

        match self {
            Self::OpenRouter => Ok(Arc::new(openrouter(key))),
            Self::OpenAi => compatible(OpenAiCompatProfile::OpenAi),
            Self::Google => native(ImageEditBackend::Google),
            Self::Fal => native(ImageEditBackend::Fal),
            Self::Kling => Ok(Arc::new(KlingProvider::new(
                key.to_owned(),
                None,
                Default::default(),
            )?)),
            Self::Venice => compatible(OpenAiCompatProfile::Venice),
            Self::Zai => compatible(OpenAiCompatProfile::Zai),
            Self::ElevenLabs => Ok(Arc::new(ElevenLabsProvider::new(key.to_owned())?)),
            Self::Mistral => Ok(Arc::new(MistralProvider::new(key.to_owned()))),
        }
    }
}

fn openrouter(key: &str) -> OpenRouterProvider {
    OpenRouterProvider::new(key.to_owned()).with_app_name("Thingy".into())
}

/// The services with a key, in the order they are used.
#[derive(Clone, Default)]
pub(crate) struct Services {
    clients: Vec<(Service, Arc<dyn LlmProvider>)>,
    /// Native catalog for image parameters and video prices.
    catalog: Option<Arc<OpenRouterProvider>>,
}

/// A model of a service with a key.
pub(super) struct Picked {
    pub(super) service: Service,
    pub(super) model: String,
    pub(super) client: Arc<dyn LlmProvider>,
}

impl Services {
    /// The services `key` gives a key for; one that cannot start is logged and left out.
    pub(crate) fn new(key: impl Fn(Service) -> Option<SecretString>) -> Self {
        let clients = <Service as strum::IntoEnumIterator>::iter().filter_map(|service| {
            match service.client(&key(service)?) {
                Ok(client) => Some((service, client)),
                Err(error) => {
                    log::warn!("media: unable to start {}: {error:#}", service.name());
                    None
                }
            }
        });
        Self {
            clients: clients.collect(),
            catalog: key(Service::OpenRouter).map(|key| Arc::new(openrouter(key.expose_secret()))),
        }
    }

    #[cfg(test)]
    pub(super) fn for_test(
        clients: Vec<(Service, Arc<dyn LlmProvider>)>,
        catalog: Arc<OpenRouterProvider>,
    ) -> Self {
        Self {
            clients,
            catalog: Some(catalog),
        }
    }

    /// Only these catalogs expose image parameters. A slow catalog must not block an edit.
    pub(super) async fn image_parameters(
        &self,
        picked: &Picked,
    ) -> Option<BTreeMap<String, Value>> {
        let lookup = async {
            match picked.service {
                Service::OpenRouter => self
                    .catalog
                    .as_ref()?
                    .list_image_models()
                    .await
                    .ok()?
                    .into_iter()
                    .find(|entry| entry.id == picked.model)
                    .map(|entry| entry.supported_parameters),
                Service::Venice => picked
                    .client
                    .list_models()
                    .await?
                    .into_iter()
                    .find(|entry| entry.id == picked.model)
                    .map(|entry| entry.image.parameters),
                _ => None,
            }
        };
        tokio::time::timeout(Duration::from_secs(2), lookup)
            .await
            .ok()
            .flatten()
    }

    /// About what `request` costs with `picked` in dollars, or `None` where nobody says.
    pub(super) async fn price(
        &self,
        picked: &Picked,
        request: &VideoGenRequest,
    ) -> Option<Decimal> {
        if picked.service != Service::OpenRouter {
            return None;
        }

        let models = match self.catalog.as_ref()?.list_video_models().await {
            Ok(models) => models,
            Err(error) => {
                log::warn!("media: unable to read the video prices: {error:#}");
                return None;
            }
        };
        models
            .iter()
            .find(|model| model.id == picked.model)?
            .estimate_usd(&VideoPriceQuery::from(request))
    }

    /// Whether a service with a key can make it.
    pub(super) fn can(&self, making: Making) -> bool {
        self.clients
            .iter()
            .any(|(service, _)| service.makes(making))
    }

    pub(super) fn slugs(&self) -> String {
        let slugs: Vec<&str> = self
            .clients
            .iter()
            .map(|(service, _)| service.as_ref())
            .collect();
        slugs.join(", ")
    }

    /// `model`, as `service:model`, or the first default there is for `making`.
    pub(super) fn pick(&self, model: Option<&str>, making: Making) -> Result<Picked> {
        let Some(model) = model else {
            return self
                .clients
                .iter()
                .find_map(|(service, client)| {
                    Some(Picked {
                        service: *service,
                        model: service.default_model(making)?.to_owned(),
                        client: client.clone(),
                    })
                })
                .context("No service with a key has a usual model for this: find one with media_models and give it as `model`.");
        };
        let (slug, name) = model
            .split_once(':')
            .filter(|(_, name)| !name.is_empty())
            .context("Give `model` as service:model, as media_models lists it.")?;
        let service = Service::from_str(slug).ok();
        let (service, client) = self
            .clients
            .iter()
            .find(|(own, _)| Some(*own) == service)
            .with_context(|| {
                format!(
                    "There is no key for {slug}. Services with one: {}.",
                    self.slugs()
                )
            })?;
        ensure!(
            service.makes(making),
            "{} does not make that here.",
            service.name()
        );
        ensure!(
            name.len() <= 200,
            "That model name is too long to be a real one."
        );

        Ok(Picked {
            service: *service,
            model: name.to_owned(),
            client: client.clone(),
        })
    }

    /// The services as flashmind's model listing takes them.
    pub(super) fn registry(&self, making: Making) -> ProviderRegistry {
        let clients: HashMap<Provider, Arc<dyn LlmProvider>> = self
            .clients
            .iter()
            .filter(|(service, _)| service.makes(making))
            .map(|(service, client)| {
                let provider = match service {
                    Service::OpenRouter => Provider::OpenRouter,
                    Service::OpenAi => Provider::OpenAi,
                    Service::Mistral => Provider::Mistral,
                    other => Provider::Custom(other.as_ref().to_owned()),
                };
                (provider, client.clone())
            })
            .collect();
        Arc::new(clients)
    }
}
