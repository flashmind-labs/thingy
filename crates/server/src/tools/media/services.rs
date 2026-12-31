//! The services that make media, and the models each uses when a call names none.

use super::providers::{GoogleMediaProvider, OpenAiMediaProvider, normalize_usd};
use crate::{
    protocol::{MediaModelPrice, MediaPriceUnit, ServerServiceKey},
    voice::GEORGE,
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use flashmind::{
    llm::{
        KlingProvider, MistralProvider, OpenAiCompatProfile, OpenAiProvider, OpenRouterProvider,
        elevenlabs::ElevenLabsProvider,
        image_edit::{ImageEditBackend, ImageEditProvider},
        openrouter::{ImageModelEndpoint, VideoPriceQuery, image_endpoint_pricing},
    },
    types::{ImagePriceUnit, LlmProvider, Provider, ProviderRegistry, VideoGenRequest},
};
use futures::future::join_all;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    str::FromStr,
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;

/// Per-service timeout when reading live media model prices for the picker.
const MEDIA_PRICE_TIMEOUT: Duration = Duration::from_secs(8);

/// Curated OpenRouter image models shown in the desktop composer and image editor.
const OPENROUTER_IMAGE_MODELS: [&str; 5] = [
    "black-forest-labs/flux-3-1-image",
    "google/gemini-nano-banana-3",
    "openai/gpt-image-2.5-flare",
    "qwen/qwen-image-3",
    "qwen/qwen-image-3-pro",
];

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

    /// Live per-unit prices for connected OpenRouter, fal and Venice media models.
    /// Returns `None` when priced services are configured and every upstream fetch failed.
    pub(crate) async fn media_prices(&self) -> Option<Vec<MediaModelPrice>> {
        let openrouter = self.catalog.clone();
        let catalog_clients: Vec<(Service, Arc<dyn LlmProvider>)> = self
            .clients
            .iter()
            .filter(|(service, _)| matches!(service, Service::Fal | Service::Venice))
            .map(|(service, client)| (*service, client.clone()))
            .collect();

        if openrouter.is_none() && catalog_clients.is_empty() {
            return Some(Vec::new());
        }

        let openrouter_future = async {
            let Some(provider) = openrouter else {
                return (false, Vec::new());
            };
            let video_future = timeout(MEDIA_PRICE_TIMEOUT, provider.list_video_models());
            let image_futures = OPENROUTER_IMAGE_MODELS.map(|slug| {
                let provider = provider.clone();
                async move {
                    let endpoints =
                        timeout(MEDIA_PRICE_TIMEOUT, provider.image_model_endpoints(slug)).await;
                    (slug, endpoints)
                }
            });
            let (videos, images) = tokio::join!(video_future, join_all(image_futures));
            let mut succeeded = false;
            let mut out = Vec::new();

            match videos {
                Ok(Ok(models)) => {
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
                            out.push(MediaModelPrice {
                                id: format!("openrouter:{}", model.id),
                                usd,
                                unit: MediaPriceUnit::Second,
                            });
                        }
                    }
                }
                Ok(Err(error)) => {
                    log::warn!("media: unable to read OpenRouter video prices: {error:#}");
                }
                Err(_) => {
                    log::warn!("media: timed out reading OpenRouter video prices");
                }
            }

            for (slug, result) in images {
                match result {
                    Ok(Ok(endpoints)) => {
                        succeeded = true;
                        if let Some((usd, unit)) = openrouter_image_price(&endpoints) {
                            out.push(MediaModelPrice {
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

            (succeeded, out)
        };

        let client_futures = catalog_clients
            .into_iter()
            .map(|(service, client)| async move {
                match timeout(MEDIA_PRICE_TIMEOUT, client.list_models()).await {
                    Ok(Some(models)) => {
                        let prefix = service.as_ref();
                        let mut out = Vec::new();
                        for info in models {
                            if let Some(usd) = decimal_usd(info.pricing.video_second) {
                                out.push(MediaModelPrice {
                                    id: format!("{prefix}:{}", info.id),
                                    usd,
                                    unit: MediaPriceUnit::Second,
                                });
                            } else if let Some(usd) = decimal_usd(info.pricing.image) {
                                out.push(MediaModelPrice {
                                    id: format!("{prefix}:{}", info.id),
                                    usd,
                                    unit: MediaPriceUnit::from(info.pricing.image_unit),
                                });
                            }
                        }
                        (true, out)
                    }
                    Ok(None) => (false, Vec::new()),
                    Err(_) => {
                        log::warn!("media: timed out reading {} model prices", service.name());
                        (false, Vec::new())
                    }
                }
            });

        let ((or_ok, mut prices), client_lists) =
            tokio::join!(openrouter_future, join_all(client_futures));
        let mut any_ok = or_ok;
        for (ok, list) in client_lists {
            any_ok |= ok;
            prices.extend(list);
        }

        if !any_ok {
            return None;
        }

        prices.sort_by(|a, b| {
            a.id.cmp(&b.id)
                .then_with(|| unit_order(a.unit).cmp(&unit_order(b.unit)))
        });
        prices.dedup_by(|a, b| a.id == b.id && a.unit == b.unit);
        Some(prices)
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

fn decimal_usd(value: Option<Decimal>) -> Option<f64> {
    let usd = value?.to_f64()?;
    (usd.is_finite() && usd >= 0.0).then_some(usd)
}

fn unit_order(unit: MediaPriceUnit) -> u8 {
    match unit {
        MediaPriceUnit::Image => 0,
        MediaPriceUnit::Megapixel => 1,
        MediaPriceUnit::Second => 2,
        MediaPriceUnit::Unknown => 3,
    }
}

fn openrouter_image_price(endpoints: &[ImageModelEndpoint]) -> Option<(f64, MediaPriceUnit)> {
    let direct = image_endpoint_pricing(endpoints);
    if let Some(usd) = decimal_usd(direct.image) {
        return Some((usd, MediaPriceUnit::from(direct.image_unit)));
    }

    let endpoint = endpoints.first()?;
    let mut unit: Option<MediaPriceUnit> = None;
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
            _ => return None,
        };
        if unit
            .replace(entry_unit)
            .is_some_and(|prev| prev != entry_unit)
        {
            return None;
        }
        if let Some(variant) = entry.variant.as_deref() {
            variants.push((variant, entry.cost_usd));
        }
    }

    let unit = unit?;
    for preferred in ["1k", "high_1k", "low_1k"] {
        if let Some((_, cost)) = variants
            .iter()
            .find(|(variant, _)| variant.eq_ignore_ascii_case(preferred))
            && let Some(usd) = decimal_usd(Some(*cost))
        {
            return Some((usd, unit));
        }
    }

    None
}
