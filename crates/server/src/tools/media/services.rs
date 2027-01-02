//! The services that make media, and the models each uses when a call names none.

use super::{
    crop::ModelInputSpec,
    grok::{self, GrokPictures},
    providers::{GoogleMediaProvider, OpenAiMediaProvider, VeniceMediaProvider, normalize_usd},
};
use crate::{
    protocol::{
        ListedMediaModel, MediaModelKind, MediaModelPrice, MediaPriceUnit, ServerServiceKey,
    },
    voice::GEORGE,
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use flashmind::{
    llm::{
        KlingProvider, MistralProvider, OpenAiCompatProfile, OpenAiProvider, OpenRouterProvider,
        XaiProvider,
        elevenlabs::ElevenLabsProvider,
        image_edit::{ImageEditBackend, ImageEditProvider},
        openrouter::{ImageModelEndpoint, VideoPriceQuery, image_endpoint_pricing},
    },
    types::{
        ImagePriceUnit, LlmProvider, ModelCategory, ModelInfo, Provider, ProviderRegistry,
        VideoGenRequest, llm::VideoModelCapabilities,
    },
};
use futures::{
    future::join_all,
    stream::{self, StreamExt},
};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    str::FromStr,
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;

/// Per-service timeout when reading live media model catalogs and prices for the picker.
const MEDIA_PRICE_TIMEOUT: Duration = Duration::from_secs(8);

/// Bounded concurrent requests when reading per-model image endpoint pricing on OpenRouter.
const OPENROUTER_ENDPOINT_CONCURRENCY: usize = 16;

/// Pictures a video call takes where the model may take several and states no count.
const UNSTATED_VIDEO_PICTURES: u32 = 4;

/// Live connected media models and prices for the composer and Image Studio pickers.
#[derive(Clone, Debug, Default)]
pub(crate) struct MediaCatalog {
    pub(crate) models: Arc<[ListedMediaModel]>,
    pub(crate) prices: Arc<[MediaModelPrice]>,
}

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

impl Making {
    fn media_kind(self) -> Option<MediaModelKind> {
        match self {
            Self::Picture | Self::Edit => Some(MediaModelKind::Image),
            Self::Video | Self::VideoFromPicture | Self::VideoFromPictures => {
                Some(MediaModelKind::Video)
            }
            Self::Speech => None,
        }
    }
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
    Xai,
    /// Pictures on a person's own Grok plan, with their sign-in and no key.
    Grok,
}

impl Service {
    /// The setting its key is kept under; OpenRouter's is the chat models' own.
    pub(crate) fn key(self) -> Option<ServerServiceKey> {
        Some(match self {
            Self::OpenRouter | Self::Grok => return None,
            Self::OpenAi => ServerServiceKey::OpenAi,
            Self::Google => ServerServiceKey::Google,
            Self::Fal => ServerServiceKey::Fal,
            Self::Venice => ServerServiceKey::Venice,
            Self::Kling => ServerServiceKey::Kling,
            Self::Zai => ServerServiceKey::Zai,
            Self::ElevenLabs => ServerServiceKey::ElevenLabs,
            Self::Mistral => ServerServiceKey::Mistral,
            Self::Xai => ServerServiceKey::Xai,
        })
    }

    pub(crate) fn from_key(key: ServerServiceKey) -> Option<Self> {
        match key {
            ServerServiceKey::OpenAi => Some(Self::OpenAi),
            ServerServiceKey::Google => Some(Self::Google),
            ServerServiceKey::Fal => Some(Self::Fal),
            ServerServiceKey::Venice => Some(Self::Venice),
            ServerServiceKey::Kling => Some(Self::Kling),
            ServerServiceKey::Zai => Some(Self::Zai),
            ServerServiceKey::ElevenLabs => Some(Self::ElevenLabs),
            ServerServiceKey::Mistral => Some(Self::Mistral),
            ServerServiceKey::Xai => Some(Self::Xai),
            ServerServiceKey::Firecrawl | ServerServiceKey::Meshy | ServerServiceKey::Unknown => {
                None
            }
        }
    }

    /// What the user knows it as.
    pub(crate) fn name(self) -> &'static str {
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
            Self::Xai => "xAI",
            Self::Grok => "Grok plan",
        }
    }

    pub(crate) fn supports_media_kind(self, kind: MediaModelKind) -> bool {
        match kind {
            MediaModelKind::Image => self.makes(Making::Picture) || self.makes(Making::Edit),
            MediaModelKind::Video => self.makes(Making::Video),
            MediaModelKind::Unknown => false,
        }
    }

    fn makes(self, making: Making) -> bool {
        let only_speaks = matches!(self, Self::ElevenLabs | Self::Mistral);

        if self == Self::Grok {
            return matches!(making, Making::Picture | Making::Edit);
        }

        match making {
            Making::Speech => {
                only_speaks || matches!(self, Self::OpenRouter | Self::OpenAi | Self::Xai)
            }
            Making::Picture => !only_speaks,
            // Z.ai only draws new pictures.
            Making::Edit => !only_speaks && !matches!(self, Self::Zai),
            // Neither OpenAI nor Z.ai has a video request to send.
            Making::Video | Making::VideoFromPicture | Making::VideoFromPictures => {
                !only_speaks && !matches!(self, Self::OpenAi | Self::Zai)
            }
        }
    }

    /// The voice its default speech model speaks with.
    pub(super) fn default_voice(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some("george"),
            Self::ElevenLabs => Some(GEORGE),
            Self::Xai => Some("eve"),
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
            (Self::Xai | Self::Grok, Making::Picture | Making::Edit) => {
                Some("grok-imagine-image-2.0")
            }
            (Self::Xai, Making::Video | Making::VideoFromPicture) => Some("grok-imagine-video"),
            (Self::Xai, Making::Speech) => Some("grok-tts"),
            (
                Self::OpenAi
                | Self::Fal
                | Self::Venice
                | Self::Kling
                | Self::Zai
                | Self::ElevenLabs
                | Self::Mistral
                | Self::Xai
                | Self::Grok,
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
            Self::OpenRouter if !request.audio_references.is_empty() => Some(
                "OpenRouter takes audio only from a public web address, which a chat file has \
                 not: use a fal model.",
            ),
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
            Self::OpenAi => {
                let profile = OpenAiCompatProfile::OpenAi;
                let url = profile.default_url().context("no address for it")?;
                let inner = OpenAiProvider::builder(url)
                    .profile(profile)
                    .provider(Provider::Custom(self.as_ref().to_owned()))
                    .api_key(key)
                    .build()?;
                Ok(Arc::new(OpenAiMediaProvider::new(
                    inner,
                    url::Url::parse(url)?,
                    key.to_owned(),
                )?))
            }
            Self::Google => Ok(Arc::new(GoogleMediaProvider::new(key.to_owned(), None)?)),
            Self::Fal => native(ImageEditBackend::Fal),
            Self::Kling => Ok(Arc::new(KlingProvider::new(
                key.to_owned(),
                None,
                Default::default(),
            )?)),
            Self::Venice => {
                let profile = OpenAiCompatProfile::Venice;
                let url = profile.default_url().context("no address for it")?;
                let inner = OpenAiProvider::builder(url)
                    .profile(profile)
                    .provider(Provider::Custom(self.as_ref().to_owned()))
                    .api_key(key)
                    .build()?;
                Ok(Arc::new(VeniceMediaProvider::new(
                    inner,
                    url,
                    key.to_owned(),
                )?))
            }
            Self::Zai => compatible(OpenAiCompatProfile::Zai),
            Self::ElevenLabs => Ok(Arc::new(ElevenLabsProvider::new(key.to_owned())?)),
            Self::Mistral => Ok(Arc::new(MistralProvider::new(key.to_owned()))),
            Self::Xai => Ok(Arc::new(XaiProvider::new(key.to_owned()))),
            Self::Grok => bail!("the Grok plan takes no key"),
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
    disabled: HashSet<(Service, MediaModelKind)>,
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
            disabled: HashSet::new(),
        }
    }

    /// Without the services that bill each call, for a turn where nobody can allow one.
    pub(super) fn free_only(mut self) -> Self {
        self.clients
            .retain(|(service, _)| *service == Service::Grok);
        self
    }

    /// Adds the caller's own Grok plan, after the services with a key.
    pub(crate) fn with_grok(mut self, pictures: Option<GrokPictures>) -> Self {
        if let Some(pictures) = pictures {
            self.clients.push((Service::Grok, Arc::new(pictures)));
        }

        self
    }

    /// The picture models of the caller's own plan. They stay out of the catalog, which
    /// everyone shares.
    pub(crate) fn plan_models(&self) -> Vec<ListedMediaModel> {
        match self
            .clients
            .iter()
            .any(|(service, _)| *service == Service::Grok)
        {
            true => provider_media_models(Service::Grok, &grok::models()),
            false => Vec::new(),
        }
    }

    pub(crate) fn with_disabled(mut self, disabled: HashSet<(Service, MediaModelKind)>) -> Self {
        self.disabled = disabled;
        self
    }

    #[cfg(test)]
    pub(super) fn for_test(
        clients: Vec<(Service, Arc<dyn LlmProvider>)>,
        catalog: Arc<OpenRouterProvider>,
    ) -> Self {
        Self {
            clients,
            catalog: Some(catalog),
            disabled: HashSet::new(),
        }
    }

    fn kind_allowed(&self, service: Service, kind: MediaModelKind) -> bool {
        service.supports_media_kind(kind) && !self.disabled.contains(&(service, kind))
    }

    fn allows(&self, service: Service, making: Making) -> bool {
        service.makes(making)
            && making
                .media_kind()
                .is_none_or(|kind| !self.disabled.contains(&(service, kind)))
    }

    /// Only these catalogs expose image parameters. A slow catalog must not block an edit.
    pub(super) async fn image_parameters_and_spec(
        &self,
        picked: &Picked,
    ) -> (Option<BTreeMap<String, Value>>, ModelInputSpec) {
        let lookup = async {
            match picked.service {
                Service::OpenRouter => {
                    let entry = self
                        .catalog
                        .as_ref()?
                        .list_image_models()
                        .await
                        .ok()?
                        .into_iter()
                        .find(|entry| entry.id == picked.model)?;
                    let max_images = entry
                        .supported_parameters
                        .get("input_references")
                        .and_then(|v| v.get("max"))
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok());
                    Some((entry.supported_parameters, max_images))
                }
                Service::Venice => {
                    let entry = picked
                        .client
                        .list_models()
                        .await?
                        .into_iter()
                        .find(|entry| entry.id == picked.model)?;
                    Some((entry.image.parameters, entry.image.max_edit_images))
                }
                _ => None,
            }
        };
        let fetched = tokio::time::timeout(Duration::from_secs(2), lookup)
            .await
            .ok()
            .flatten();
        let (params, max_images) = match fetched {
            Some((params, max_images)) => (Some(params), max_images),
            None => (None, None),
        };
        let provider = picked.client.provider();
        let spec =
            ModelInputSpec::from_model(&provider, &picked.model, max_images, params.as_ref());
        (params, spec)
    }

    /// Live models (newest release first) and per-unit prices for connected media services.
    /// Returns `None` when media services are configured and every upstream fetch failed.
    pub(crate) async fn media_catalog(&self) -> Option<MediaCatalog> {
        let or_images = self.kind_allowed(Service::OpenRouter, MediaModelKind::Image);
        let or_video = self.kind_allowed(Service::OpenRouter, MediaModelKind::Video);
        let openrouter = (or_images || or_video)
            .then(|| self.catalog.clone())
            .flatten();
        let catalog_clients: Vec<(Service, Arc<dyn LlmProvider>)> = self
            .clients
            .iter()
            .filter(|(service, _)| {
                !matches!(service, Service::OpenRouter | Service::Grok)
                    && (self.kind_allowed(*service, MediaModelKind::Image)
                        || self.kind_allowed(*service, MediaModelKind::Video))
            })
            .map(|(service, client)| (*service, client.clone()))
            .collect();

        if openrouter.is_none() && catalog_clients.is_empty() {
            return Some(MediaCatalog::default());
        }

        let openrouter_future = async {
            let Some(provider) = openrouter else {
                return (false, Vec::new(), Vec::new());
            };
            let video_future = async {
                if !or_video {
                    return None;
                }
                Some(timeout(MEDIA_PRICE_TIMEOUT, provider.list_video_models()).await)
            };
            // Only the full model list says what each video model takes.
            let inputs_future = async {
                if !or_video {
                    return HashMap::new();
                }

                let listed = timeout(MEDIA_PRICE_TIMEOUT, provider.list_models())
                    .await
                    .ok()
                    .flatten();

                if listed.is_none() {
                    log::warn!("media: unable to read what OpenRouter video models take");
                }

                listed
                    .unwrap_or_default()
                    .into_iter()
                    .map(|info| (info.id, info.video))
                    .collect::<HashMap<_, _>>()
            };
            let image_list_future = async {
                if !or_images {
                    return None;
                }
                Some(timeout(MEDIA_PRICE_TIMEOUT, provider.list_image_models()).await)
            };
            let (videos, image_list, inputs) =
                tokio::join!(video_future, image_list_future, inputs_future);
            let mut succeeded = false;
            let mut models_out = Vec::new();
            let mut prices_out = Vec::new();

            match videos {
                None => {}
                Some(Ok(Ok(models))) => {
                    succeeded = true;
                    for model in models {
                        let rate =
                            model
                                .rate_per_second(&VideoPriceQuery::default())
                                .or_else(|| {
                                    let first = model.supported_resolutions.as_deref()?.first()?;
                                    model.rate_per_second(&VideoPriceQuery {
                                        resolution: Some(first),
                                        ..VideoPriceQuery::default()
                                    })
                                });
                        if let Some(usd) = decimal_usd(rate) {
                            prices_out.push(MediaModelPrice {
                                id: format!("openrouter:{}", model.id),
                                usd,
                                unit: MediaPriceUnit::Second,
                            });
                        }

                        if !model
                            .supported_durations
                            .as_ref()
                            .is_some_and(|durations| !durations.is_empty())
                        {
                            continue;
                        }

                        let full_id = format!("openrouter:{}", model.id);
                        let uses_first_frame = model
                            .supported_frame_images
                            .iter()
                            .flatten()
                            .any(|frame| frame == "first_frame");
                        let from_text = model.id != "tbc/mischief-1";
                        let video = inputs.get(&model.id).copied().unwrap_or_default();
                        let takes_references = video.reference_images == Some(true);
                        models_out.push(ListedMediaModel {
                            label: short_catalog_label(model.name.as_deref(), &model.id),
                            id: full_id.clone(),
                            service: Service::OpenRouter.name().to_owned(),
                            kind: MediaModelKind::Video,
                            created: model.created,
                            from_text,
                            from_image_id: uses_first_frame.then(|| full_id.clone()),
                            reference_id: takes_references.then_some(full_id),
                            max_images: video_pictures(
                                Service::OpenRouter,
                                video,
                                uses_first_frame,
                                takes_references,
                            ),
                            uses_first_frame,
                            max_input_pixels: None,
                            min_input_edge: None,
                            input_divisor: None,
                            resolutions: Vec::new(),
                            aspect_ratios: Vec::new(),
                            crop_tiers: Vec::new(),
                        });
                    }
                }
                Some(Ok(Err(error))) => {
                    log::warn!("media: unable to read OpenRouter video models: {error:#}");
                }
                Some(Err(_)) => {
                    log::warn!("media: timed out reading OpenRouter video models");
                }
            }

            let mut image_slugs = Vec::new();
            match image_list {
                None => {}
                Some(Ok(Ok(models))) => {
                    succeeded = true;
                    image_slugs.reserve(models.len());
                    for model in models {
                        let refs = model.supported_parameters.get("input_references");
                        let min_refs = refs
                            .and_then(|value| value.get("min"))
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let max_refs = refs
                            .and_then(|value| value.get("max"))
                            .and_then(Value::as_u64)
                            .and_then(|value| u32::try_from(value).ok())
                            .unwrap_or(0);
                        let full_id = format!("openrouter:{}", model.id);
                        let spec = (max_refs > 0).then(|| {
                            ModelInputSpec::from_model(
                                &Provider::OpenRouter,
                                &model.id,
                                Some(max_refs),
                                Some(&model.supported_parameters),
                            )
                        });
                        image_slugs.push(model.id.clone());
                        models_out.push(ListedMediaModel {
                            label: short_catalog_label(model.name.as_deref(), &model.id),
                            id: full_id.clone(),
                            service: Service::OpenRouter.name().to_owned(),
                            kind: MediaModelKind::Image,
                            created: model.created,
                            from_text: min_refs == 0,
                            from_image_id: (max_refs > 0).then_some(full_id),
                            reference_id: None,
                            max_images: max_refs,
                            uses_first_frame: false,
                            max_input_pixels: spec.as_ref().and_then(|s| s.max_input_pixels),
                            min_input_edge: spec.as_ref().and_then(|s| s.min_input_edge),
                            input_divisor: spec.as_ref().and_then(|s| s.input_divisor),
                            resolutions: spec
                                .as_ref()
                                .map(|s| s.resolutions.clone())
                                .unwrap_or_default(),
                            aspect_ratios: spec
                                .as_ref()
                                .map(|s| s.aspect_ratios.clone())
                                .unwrap_or_default(),
                            crop_tiers: spec
                                .as_ref()
                                .map(|s| s.crop_tiers.clone())
                                .unwrap_or_default(),
                        });
                    }
                }
                Some(Ok(Err(error))) => {
                    log::warn!("media: unable to read OpenRouter image models: {error:#}");
                }
                Some(Err(_)) => {
                    log::warn!("media: timed out reading OpenRouter image models");
                }
            }

            let endpoint_results = stream::iter(image_slugs)
                .map(|slug| {
                    let provider = provider.clone();
                    async move {
                        let endpoints =
                            timeout(MEDIA_PRICE_TIMEOUT, provider.image_model_endpoints(&slug))
                                .await;
                        (slug, endpoints)
                    }
                })
                .buffer_unordered(OPENROUTER_ENDPOINT_CONCURRENCY)
                .collect::<Vec<_>>()
                .await;

            for (slug, result) in endpoint_results {
                match result {
                    Ok(Ok(endpoints)) => {
                        succeeded = true;
                        if let Some((usd, unit)) = openrouter_image_price(&endpoints) {
                            prices_out.push(MediaModelPrice {
                                id: format!("openrouter:{slug}"),
                                usd,
                                unit,
                            });
                        }
                    }
                    Ok(Err(error)) => {
                        log::warn!(
                            "media: unable to read OpenRouter image price; model={slug} error={error:#}"
                        );
                    }
                    Err(_) => {
                        log::warn!("media: timed out reading OpenRouter image price; model={slug}");
                    }
                }
            }

            (succeeded, models_out, prices_out)
        };

        let client_futures = catalog_clients.into_iter().map(|(service, client)| {
            let allow_images = self.kind_allowed(service, MediaModelKind::Image);
            let allow_video = self.kind_allowed(service, MediaModelKind::Video);
            async move {
                match timeout(MEDIA_PRICE_TIMEOUT, client.list_models()).await {
                    Ok(Some(models)) => {
                        let prefix = service.as_ref();
                        let listed: Vec<ListedMediaModel> = provider_media_models(service, &models)
                            .into_iter()
                            .filter(|entry| match entry.kind {
                                MediaModelKind::Image => allow_images,
                                MediaModelKind::Video => allow_video,
                                MediaModelKind::Unknown => false,
                            })
                            .collect();
                        let mut prices_out = Vec::new();
                        for info in models {
                            if allow_video && let Some(usd) = decimal_usd(info.pricing.video_second)
                            {
                                prices_out.push(MediaModelPrice {
                                    id: format!("{prefix}:{}", info.id),
                                    usd,
                                    unit: MediaPriceUnit::Second,
                                });
                            } else if allow_images
                                && let Some(usd) = decimal_usd(info.pricing.image)
                            {
                                prices_out.push(MediaModelPrice {
                                    id: format!("{prefix}:{}", info.id),
                                    usd,
                                    unit: MediaPriceUnit::from(info.pricing.image_unit),
                                });
                            }
                        }
                        (true, listed, prices_out)
                    }
                    Ok(None) => (false, Vec::new(), Vec::new()),
                    Err(_) => {
                        log::warn!("media: timed out reading {} model catalog", service.name());
                        (false, Vec::new(), Vec::new())
                    }
                }
            }
        });

        let ((or_ok, mut models, mut prices), client_lists) =
            tokio::join!(openrouter_future, join_all(client_futures));
        let mut any_ok = or_ok;
        for (ok, listed, priced) in client_lists {
            any_ok |= ok;
            models.extend(listed);
            prices.extend(priced);
        }

        if !any_ok {
            return None;
        }

        models.sort_by(|a, b| {
            b.created
                .unwrap_or(0)
                .cmp(&a.created.unwrap_or(0))
                .then_with(|| a.id.cmp(&b.id))
        });
        models.dedup_by(|a, b| a.id == b.id && a.kind == b.kind);

        prices.sort_by(|a, b| {
            a.id.cmp(&b.id)
                .then_with(|| unit_order(a.unit).cmp(&unit_order(b.unit)))
        });
        prices.dedup_by(|a, b| a.id == b.id && a.unit == b.unit);

        Some(MediaCatalog {
            models: models.into(),
            prices: prices.into(),
        })
    }

    /// Estimates USD cost for an image call when the provider stream did not include an invoice.
    pub(super) async fn estimate_image_cost(
        &self,
        picked: &Picked,
        dimensions: Option<(u32, u32)>,
    ) -> Option<Decimal> {
        let scale_megapixels = |rate: Decimal| -> Option<Decimal> {
            let (w, h) = dimensions?;
            let pixels = Decimal::from(u64::from(w) * u64::from(h));
            Some(normalize_usd(rate * pixels / Decimal::from(1_000_000u64)))
        };

        let lookup = async {
            match picked.service {
                Service::Fal | Service::Venice => {
                    let models = picked.client.list_models().await?;
                    let info = models.into_iter().find(|entry| entry.id == picked.model)?;
                    let rate = info.pricing.image?;
                    match info.pricing.image_unit {
                        ImagePriceUnit::Image => Some(normalize_usd(rate)),
                        ImagePriceUnit::Megapixel => scale_megapixels(rate),
                    }
                }
                Service::OpenRouter => {
                    let endpoints = self
                        .catalog
                        .as_ref()?
                        .image_model_endpoints(&picked.model)
                        .await
                        .ok()?;
                    let (usd, unit) = openrouter_image_price(&endpoints)?;
                    let rate = Decimal::from_f64_retain(usd)?;
                    match unit {
                        MediaPriceUnit::Image => Some(normalize_usd(rate)),
                        MediaPriceUnit::Megapixel => scale_megapixels(rate),
                        _ => None,
                    }
                }
                _ => None,
            }
        };

        timeout(Duration::from_secs(2), lookup).await.ok().flatten()
    }

    /// About what `request` costs with `picked` in dollars, or `None` where nobody says.
    pub(super) async fn price(
        &self,
        picked: &Picked,
        request: &VideoGenRequest,
    ) -> Option<Decimal> {
        // These put a rate per second on their model list.
        if matches!(picked.service, Service::Fal | Service::Venice) {
            let seconds = Decimal::from(request.duration?);
            let models = timeout(MEDIA_PRICE_TIMEOUT, picked.client.list_models()).await;
            let model = models.ok()??.into_iter().find(|m| m.id == picked.model)?;
            return Some(normalize_usd(model.pricing.video_second? * seconds));
        }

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

    /// The endpoint for what `request` sends: fal has one for each input, and each one's
    /// schema says what it takes. Refuses what none takes, so the user never allows a call
    /// that cannot run.
    pub(super) async fn route_video(
        &self,
        mut picked: Picked,
        request: &VideoGenRequest,
    ) -> Result<Picked> {
        let frames = !request.frame_images.is_empty();
        let references = !request.input_references.is_empty();
        let audio = !request.audio_references.is_empty();

        if picked.service != Service::Fal {
            if audio {
                let video = picked.client.video_capabilities(&picked.model).await;
                ensure!(
                    video.and_then(|video| video.audio_references) != Some(false),
                    "{} takes no audio files.",
                    picked.model
                );
            }
            return Ok(picked);
        }

        if !(frames || references || audio) {
            return Ok(picked);
        }

        // The endpoint for the pictures first, then the named one. Audio is mostly on the
        // reference endpoint, whatever the pictures are.
        let mut endpoints = Vec::new();

        if references {
            endpoints.push(fal_endpoint(&picked.model, "reference-to-video"));
        } else if frames {
            endpoints.push(fal_endpoint(&picked.model, "image-to-video"));
        }

        endpoints.push(picked.model.clone());

        if audio {
            endpoints.push(fal_endpoint(&picked.model, "reference-to-video"));
        }

        for endpoint in endpoints {
            let Some(video) = picked.client.video_capabilities(&endpoint).await else {
                continue;
            };
            let takes = (!frames || video.first_frame == Some(true))
                && (!references || video.reference_images == Some(true))
                && (!audio || video.audio_references == Some(true));

            if takes {
                picked.model = endpoint;
                return Ok(picked);
            }
        }

        bail!(
            "{} has no endpoint that takes all of that, or fal could not be read.",
            picked.model
        )
    }

    /// Whether a service with a key can make it.
    /// Why `model` cannot do `making` here, as [`Self::pick`] tells it.
    pub(crate) fn check(&self, model: &str, making: Making) -> Result<()> {
        self.pick(Some(model), making).map(drop)
    }

    pub(super) fn can(&self, making: Making) -> bool {
        self.clients
            .iter()
            .any(|(service, _)| self.allows(*service, making))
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
                .filter(|(service, _)| self.allows(*service, making))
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
        if let Some(kind) = making.media_kind() {
            let label = match kind {
                MediaModelKind::Image => "images",
                MediaModelKind::Video => "video",
                MediaModelKind::Unknown => "media",
            };
            ensure!(
                !self.disabled.contains(&(*service, kind)),
                "{} is turned off for {label} in Settings > Models.",
                service.name()
            );
        }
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
            .filter(|(service, _)| self.allows(*service, making))
            .map(|(service, client)| (provider_for_service(*service), client.clone()))
            .collect();
        Arc::new(clients)
    }
}

fn short_catalog_label(name: Option<&str>, id: &str) -> String {
    if let Some(raw) = name.map(str::trim).filter(|raw| !raw.is_empty()) {
        if let Some((_, tail)) = raw.split_once(": ") {
            let trimmed = tail.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
        return raw.to_owned();
    }

    let tail = id.rsplit('/').next().unwrap_or(id);
    tail.to_owned()
}

fn provider_for_service(service: Service) -> Provider {
    match service {
        Service::OpenRouter => Provider::OpenRouter,
        Service::OpenAi => Provider::OpenAi,
        Service::Mistral => Provider::Mistral,
        other => Provider::Custom(other.as_ref().to_owned()),
    }
}

/// What a video model can start from, and the ids that take each.
struct VideoInputs {
    label: String,
    from_text: bool,
    from_image: Option<String>,
    reference: Option<String>,
}

/// The endpoint beside fal's text one `model` for another `input`.
fn fal_endpoint(model: &str, input: &str) -> String {
    let base = model.strip_suffix("/text-to-video").unwrap_or(model);
    format!("{base}/{input}")
}

/// fal has one endpoint for each input. The text one stands for the model, and the others
/// stay listed as what only takes pictures.
fn fal_video_inputs(
    info: &ModelInfo,
    takes_picture: bool,
    listed: &HashMap<&str, &ModelInfo>,
) -> VideoInputs {
    let label = short_catalog_label(info.name.as_deref(), &info.id);

    if takes_picture {
        return VideoInputs {
            label,
            from_text: false,
            from_image: Some(info.id.clone()),
            reference: None,
        };
    }

    let sibling = |input: &str| {
        let id = fal_endpoint(&info.id, input);
        listed.contains_key(id.as_str()).then_some(id)
    };

    VideoInputs {
        label: without_words(&label, "text to video"),
        from_text: true,
        from_image: sibling("image-to-video"),
        reference: sibling("reference-to-video"),
    }
}

/// Most pictures a call sends a video model, from what its provider says of it.
fn video_pictures(
    service: Service,
    video: VideoModelCapabilities,
    first_frame: bool,
    takes_references: bool,
) -> u32 {
    if takes_references {
        return video
            .max_reference_images
            .unwrap_or(UNSTATED_VIDEO_PICTURES);
    }

    match (video.reference_images, service) {
        // Unknown is not no: these send them and let the provider answer.
        (None, Service::Google | Service::OpenRouter) => UNSTATED_VIDEO_PICTURES,
        _ => u32::from(first_frame),
    }
}

/// The inputs of a video model on the services other than fal. The label is the caller's.
fn video_inputs(
    info: &ModelInfo,
    is_vid_gen: bool,
    is_i2v: bool,
    listed: &HashMap<&str, &ModelInfo>,
) -> VideoInputs {
    let id = info.id.as_str();
    let lower = id.to_ascii_lowercase();
    let i2v_only = lower.contains("-image-to-video");
    let non_text_variant = i2v_only
        || lower.contains("-reference-to-video")
        || lower.contains("-video-to-video")
        || lower.contains("-edit-video");
    let sibling = lower
        .contains("-text-to-video")
        .then(|| id.replace("-text-to-video", "-image-to-video"))
        .filter(|sibling| listed.contains_key(sibling.as_str()));
    let from_image = match is_i2v || i2v_only {
        true => Some(id.to_owned()),
        false => sibling,
    };

    VideoInputs {
        label: String::new(),
        from_text: is_vid_gen && !non_text_variant,
        from_image,
        reference: (info.video.reference_images == Some(true)).then(|| id.to_owned()),
    }
}

/// `label` without `words`, whatever their case: fal ends names with `Text to Video`.
fn without_words(label: &str, words: &str) -> String {
    let Some(start) = label.to_ascii_lowercase().find(words) else {
        return label.to_owned();
    };
    let rest = format!("{}{}", &label[..start], &label[start + words.len()..]);
    rest.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn provider_media_models(service: Service, infos: &[ModelInfo]) -> Vec<ListedMediaModel> {
    let prefix = service.as_ref();
    let service_name = service.name();
    let provider = provider_for_service(service);
    let fal = service == Service::Fal;
    let info_by_id: HashMap<&str, &ModelInfo> =
        infos.iter().map(|info| (info.id.as_str(), info)).collect();
    let mut out = Vec::new();

    for info in infos {
        let lower = info.id.to_ascii_lowercase();
        let created = info.created_at.map(|dt| dt.timestamp());
        let full_id = format!("{prefix}:{}", info.id);
        let label = short_catalog_label(info.name.as_deref(), &info.id);

        let openai_image = service == Service::OpenAi
            && (lower.starts_with("gpt-image-") || lower.starts_with("dall-e-"))
            && !lower.contains("realtime")
            && !lower.contains("audio");
        let zai_image =
            service == Service::Zai && (lower.contains("image") || lower.starts_with("cogview"));

        let is_img_gen = ModelCategory::ImageGeneration.matches(info) || openai_image || zai_image;
        let is_img_edit = (ModelCategory::ImageEditing.matches(info)
            || (service == Service::OpenAi
                && (lower.starts_with("gpt-image-") || lower.starts_with("dall-e-2"))))
            && service.makes(Making::Edit);

        if is_img_gen || is_img_edit {
            let edit_slash = format!("{}/edit", info.id);
            let edit_dash = format!("{}-edit", info.id);
            // fal also names the pair after what each takes.
            let named_edits: Vec<String> = match info.id.strip_suffix("/text-to-image") {
                Some(base) if fal => ["image-to-image", "edit-image", "edit"]
                    .map(|input| format!("{base}/{input}"))
                    .into(),
                _ => Vec::new(),
            };
            let edit_slug = if is_img_edit {
                Some(info.id.as_str())
            } else {
                [&edit_slash, &edit_dash]
                    .into_iter()
                    .chain(&named_edits)
                    .map(String::as_str)
                    .find(|slug| info_by_id.contains_key(slug))
            };
            let from_image_id = edit_slug.map(|slug| format!("{prefix}:{slug}"));
            let edit_info = edit_slug
                .and_then(|slug| info_by_id.get(slug).copied())
                .unwrap_or(info);
            let spec = edit_slug.map(|slug| {
                ModelInputSpec::from_model(
                    &provider,
                    slug,
                    edit_info.image.max_edit_images,
                    (!edit_info.image.parameters.is_empty()).then_some(&edit_info.image.parameters),
                )
            });
            let max_images = if let Some(ref spec) = spec {
                spec.max_images
                    .or(edit_info.image.max_edit_images)
                    .unwrap_or(4)
                    .max(1)
            } else {
                0
            };
            out.push(ListedMediaModel {
                id: full_id.clone(),
                label: match fal {
                    true => without_words(&label, "text to image"),
                    false => label.clone(),
                },
                service: service_name.to_owned(),
                kind: MediaModelKind::Image,
                created,
                from_text: is_img_gen,
                from_image_id,
                reference_id: None,
                max_images,
                uses_first_frame: false,
                max_input_pixels: spec.as_ref().and_then(|s| s.max_input_pixels),
                min_input_edge: spec.as_ref().and_then(|s| s.min_input_edge),
                input_divisor: spec.as_ref().and_then(|s| s.input_divisor),
                resolutions: spec
                    .as_ref()
                    .map(|s| s.resolutions.clone())
                    .unwrap_or_default(),
                aspect_ratios: spec
                    .as_ref()
                    .map(|s| s.aspect_ratios.clone())
                    .unwrap_or_default(),
                crop_tiers: spec
                    .as_ref()
                    .map(|s| s.crop_tiers.clone())
                    .unwrap_or_default(),
            });
        }

        let is_vid_gen =
            ModelCategory::VideoGeneration.matches(info) && service.makes(Making::Video);
        let is_i2v =
            ModelCategory::ImageToVideo.matches(info) && service.makes(Making::VideoFromPicture);
        if is_vid_gen || is_i2v {
            let listed = match fal {
                true => fal_video_inputs(info, is_i2v, &info_by_id),
                false => VideoInputs {
                    label,
                    ..video_inputs(info, is_vid_gen, is_i2v, &info_by_id)
                },
            };
            // Kling takes even one attached picture as a reference, where it takes any.
            let uses_first_frame = listed.from_image.is_some()
                && !(service == Service::Kling && listed.reference.is_some());
            let max_images = video_pictures(
                service,
                info.video,
                listed.from_image.is_some(),
                listed.reference.is_some(),
            );
            out.push(ListedMediaModel {
                id: full_id,
                label: listed.label,
                service: service_name.to_owned(),
                kind: MediaModelKind::Video,
                created,
                from_text: listed.from_text,
                from_image_id: listed.from_image.map(|slug| format!("{prefix}:{slug}")),
                reference_id: listed.reference.map(|slug| format!("{prefix}:{slug}")),
                max_images,
                uses_first_frame,
                max_input_pixels: None,
                min_input_edge: None,
                input_divisor: None,
                resolutions: Vec::new(),
                aspect_ratios: Vec::new(),
                crop_tiers: Vec::new(),
            });
        }
    }

    if fal {
        tell_apart(&mut out);
    }

    out
}

/// fal gives some models one name, so what differs in their ids is added to it.
fn tell_apart(models: &mut [ListedMediaModel]) {
    let mut named = BTreeMap::<(bool, String), Vec<usize>>::new();

    for (at, model) in models.iter().enumerate() {
        if model.from_text {
            let video = model.kind == MediaModelKind::Video;
            named
                .entry((video, model.label.clone()))
                .or_default()
                .push(at);
        }
    }

    for ((_, label), same) in named {
        if same.len() < 2 {
            continue;
        }

        // The first segment is who made it, and the input is the same for all.
        let parts: Vec<Vec<String>> = same
            .iter()
            .map(|&at| {
                models[at]
                    .id
                    .split('/')
                    .skip(1)
                    .filter(|part| !matches!(*part, "text-to-video" | "text-to-image"))
                    .map(str::to_owned)
                    .collect()
            })
            .collect();
        let common = (0..)
            .take_while(|&i| {
                parts[0]
                    .get(i)
                    .is_some_and(|first| parts.iter().all(|other| other.get(i) == Some(first)))
            })
            .count();

        for (&at, own) in same.iter().zip(&parts) {
            if own.len() > common {
                models[at].label = format!("{label} ({})", own[common..].join("/"));
            }
        }
    }
}

fn decimal_usd(value: Option<Decimal>) -> Option<f64> {
    let usd = value?.to_f64()?;
    (usd.is_finite() && usd >= 0.0).then_some(usd)
}

fn unit_order(unit: MediaPriceUnit) -> u8 {
    match unit {
        MediaPriceUnit::Image => 0,
        MediaPriceUnit::Megapixel => 1,
        MediaPriceUnit::MillionTokens => 2,
        MediaPriceUnit::Second => 3,
        MediaPriceUnit::Unknown => 4,
    }
}

fn openrouter_image_price(endpoints: &[ImageModelEndpoint]) -> Option<(f64, MediaPriceUnit)> {
    let direct = image_endpoint_pricing(endpoints);
    if let Some(usd) = decimal_usd(direct.image) {
        return Some((usd, MediaPriceUnit::from(direct.image_unit)));
    }

    let endpoint = endpoints.first()?;
    let mut unit: Option<MediaPriceUnit> = None;
    let mut mixed_1mp_sum = Decimal::ZERO;
    let mut saw_image_base = false;
    let mut saw_mp_base = false;
    let mut mixed_only_base = true;
    let mut token_rate: Option<Decimal> = None;
    let mut variants: Vec<(&str, Decimal)> = Vec::new();

    for entry in &endpoint.pricing {
        if entry.billable != "output_image" {
            continue;
        }
        if entry.unit == "request" && entry.variant.is_some() {
            continue;
        }
        if entry.cost_usd.is_sign_negative() {
            return None;
        }
        let entry_unit = match entry.unit.as_str() {
            "image" => MediaPriceUnit::Image,
            "megapixel" => MediaPriceUnit::Megapixel,
            "token" => MediaPriceUnit::MillionTokens,
            _ => return None,
        };
        if entry.variant.is_none()
            && matches!(
                entry_unit,
                MediaPriceUnit::Image | MediaPriceUnit::Megapixel
            )
        {
            mixed_1mp_sum += entry.cost_usd;
            saw_image_base |= entry_unit == MediaPriceUnit::Image;
            saw_mp_base |= entry_unit == MediaPriceUnit::Megapixel;
        } else {
            mixed_only_base = false;
        }
        if unit
            .replace(entry_unit)
            .is_some_and(|prev| prev != entry_unit)
        {
            unit = Some(MediaPriceUnit::Unknown);
        }
        if entry_unit == MediaPriceUnit::MillionTokens && token_rate.is_none() {
            token_rate = Some(entry.cost_usd);
        }
        if let Some(variant) = entry.variant.as_deref() {
            variants.push((variant, entry.cost_usd));
        }
    }

    match unit? {
        MediaPriceUnit::MillionTokens => {
            let per_million = token_rate? * Decimal::from(1_000_000u64);
            decimal_usd(Some(per_million)).map(|usd| (usd, MediaPriceUnit::MillionTokens))
        }
        MediaPriceUnit::Unknown => {
            if mixed_only_base && saw_image_base && saw_mp_base {
                return decimal_usd(Some(mixed_1mp_sum)).map(|usd| (usd, MediaPriceUnit::Image));
            }
            None
        }
        unit @ (MediaPriceUnit::Image | MediaPriceUnit::Megapixel) => {
            for preferred in ["1k", "medium_1k", "high_1k", "low_1k"] {
                if let Some((_, cost)) = variants
                    .iter()
                    .find(|(variant, _)| variant.eq_ignore_ascii_case(preferred))
                    && let Some(usd) = decimal_usd(Some(*cost))
                {
                    return Some((usd, unit));
                }
            }
            let min_cost = variants.iter().map(|(_, cost)| *cost).min()?;
            decimal_usd(Some(min_cost)).map(|usd| (usd, unit))
        }
        MediaPriceUnit::Second => None,
    }
}
