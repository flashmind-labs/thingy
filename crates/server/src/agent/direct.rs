//! The services whose chat models run on the server's own key for them, without
//! OpenRouter between.

use super::venice::VeniceChat;
use crate::protocol::ServerServiceKey;
use anyhow::{Context, Result};
use flashmind::{
    llm::{MistralProvider, OpenAiCompatProfile, OpenAiProvider, XaiProvider},
    types::{LlmProvider, Model, ModelCapabilities, Provider},
};
use secrecy::{ExposeSecret, SecretString};
use std::sync::Arc;

/// A service chat can run on with its key. Its string is the provider part of its
/// model ids, as in `mistral:<model>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum DirectService {
    Mistral,
    Venice,
    Zai,
    Xai,
}

impl DirectService {
    pub const ALL: [Self; 4] = [Self::Mistral, Self::Venice, Self::Zai, Self::Xai];

    pub(crate) fn of(model: &Model) -> Option<Self> {
        match &model.provider {
            Provider::Mistral => Some(Self::Mistral),
            Provider::Custom(name) => name.parse().ok(),
            _ => None,
        }
    }

    /// The service and model name of an id such as `zai:<model>`.
    pub(crate) fn of_id(id: &str) -> Option<(Self, &str)> {
        let (service, name) = id.split_once(':')?;
        Some((service.parse().ok()?, name))
    }

    pub(crate) fn model_id(self, name: &str) -> String {
        format!("{}:{name}", Into::<&str>::into(self))
    }

    pub fn key(self) -> ServerServiceKey {
        match self {
            Self::Mistral => ServerServiceKey::Mistral,
            Self::Venice => ServerServiceKey::Venice,
            Self::Zai => ServerServiceKey::Zai,
            Self::Xai => ServerServiceKey::Xai,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mistral => "Mistral",
            Self::Venice => "Venice",
            Self::Zai => "Z.ai",
            Self::Xai => "xAI",
        }
    }

    pub(crate) fn not_connected(self) -> &'static str {
        match self {
            Self::Mistral => "Mistral is not connected. Add a Mistral key in Settings > Models.",
            Self::Venice => "Venice is not connected. Add a Venice key in Settings > Models.",
            Self::Zai => "Z.ai is not connected. Add a Z.ai key in Settings > Models.",
            Self::Xai => "xAI is not connected. Add an xAI key in Settings > Models.",
        }
    }

    pub(crate) fn not_shared(self) -> &'static str {
        match self {
            Self::Mistral => "This server does not share Mistral for chats. Pick a ChatGPT model.",
            Self::Venice => "This server does not share Venice for chats. Pick a ChatGPT model.",
            Self::Zai => "This server does not share Z.ai for chats. Pick a ChatGPT model.",
            Self::Xai => "This server does not share xAI for chats. Pick a ChatGPT model.",
        }
    }

    pub(crate) fn turned_off(self) -> &'static str {
        match self {
            Self::Mistral => "Mistral is turned off for chat. Allow it in Settings > Models.",
            Self::Venice => "Venice is turned off for chat. Allow it in Settings > Models.",
            Self::Zai => "Z.ai is turned off for chat. Allow it in Settings > Models.",
            Self::Xai => "xAI is turned off for chat. Allow it in Settings > Models.",
        }
    }

    /// The service's own API address.
    pub(crate) fn default_url(self) -> &'static str {
        match self {
            Self::Mistral => "https://api.mistral.ai",
            Self::Venice => "https://api.venice.ai/api/v1",
            Self::Zai => "https://api.z.ai/api/paas/v4",
            Self::Xai => "https://api.x.ai/v1",
        }
    }

    pub(crate) fn connect(self, key: &SecretString, url: &str) -> Result<Arc<dyn LlmProvider>> {
        match self {
            Self::Mistral => {
                let client = MistralProvider::new(key.expose_secret()).with_base_url(url)?;
                Ok(Arc::new(client))
            }
            Self::Venice => Ok(Arc::new(VeniceChat::connect(key, url)?)),
            Self::Zai => {
                let client = OpenAiProvider::builder(url)
                    .profile(OpenAiCompatProfile::Zai)
                    .provider(Provider::Custom(Into::<&str>::into(self).to_owned()))
                    .api_key(key.expose_secret())
                    .build()
                    .context("building the Z.ai client")?;
                Ok(Arc::new(client))
            }
            Self::Xai => {
                let client = XaiProvider::new(key.expose_secret()).with_base_url(url.parse()?)?;
                Ok(Arc::new(client))
            }
        }
    }

    /// Whether `name`, as the service lists it, is a model to chat with.
    pub(crate) fn chats(self, name: &str) -> bool {
        // xAI lists its picture, video and speech models with the rest.
        if self == Self::Xai {
            return !name.contains("imagine") && !name.contains("tts");
        }

        // Z.ai's list does not say what a model is for.
        self != Self::Zai
            || !["image", "ocr", "asr"]
                .iter()
                .any(|kind| name.contains(kind))
    }

    /// Corrects what the library assumes of a model whose service does not say.
    pub(crate) fn correct(self, name: &str, capabilities: &mut ModelCapabilities) {
        if self == Self::Zai {
            // As Z.ai's docs had it in December 2026: the `v` models (such as glm-4.6v),
            // glm-5.4 and glm-5.3-flash take pictures, the rest text only.
            let version = name.split('-').nth(1);
            capabilities.images = version.is_some_and(|version| version.ends_with('v'))
                || name.starts_with("glm-5.4")
                || name.starts_with("glm-5.3-flash");
            capabilities.documents = false;
        }
    }
}
