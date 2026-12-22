//! The embedding models memories can be kept in, each with the cuts its scores need.
//!
//! Each model scores the same pair of texts differently (gemini-embedding-2 puts
//! unrelated memories at a cosine of about 0.5, text-embedding-3-small at about
//! 0.1), so every threshold is per model. A store score is `1 - L2 / 2` over unit
//! vectors; `Thresholds` holds cosines and `EmbeddingModel::score` turns one into
//! a store score.

use super::routed_embedding::RoutedEmbedding;
use crate::config::Config;
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use flashmind::memory::{EmbeddingProvider, OpenAIEmbedding};
use flashmind::types::{Model, ProviderPreferences};
use secrecy::SecretString;
use std::collections::HashMap;
use std::sync::Arc;

/// The model a server uses unless its config names another.
pub const DEFAULT_MODEL: &str = "google/gemini-embedding-2";
/// The model memories were embedded with before the model became a setting.
pub const LEGACY_MODEL: &str = "openai/text-embedding-3-small";

/// Cosines a memory needs against a text, for one model.
///
/// Each maps a cut tuned on text-embedding-3-small onto the model with
/// `scripts/embedding_thresholds.py`, over the labelled pairs in
/// `src/tests/embedding_pairs.json`. Tune them here.
///
/// The memory RAG evaluation's best-F1 cuts (54 hand-labelled turns, query with
/// context) were 0.51 for 3-small, 0.72 for Gemini and 0.63 for Voyage 4 Large.
/// Recall takes the top few above `recall` instead, so `recall` is a floor
/// below those: 0.35 on 3-small, mapped onto the others the same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// The floor of automatic recall into a turn's prompt, which takes the
    /// closest few above it.
    pub recall: f32,
    /// The same fact said again.
    pub duplicate: f32,
    /// Close enough to tell curation a scope may need a look.
    pub near: f32,
    /// Shown to the keeper as possibly about the same thing.
    pub related: f32,
    /// What a `memory` recall returns, its keyword bonus included.
    pub recallable: f32,
}

/// One of `Thresholds`, picked by the caller and read from the model it searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Recall,
    Duplicate,
    Near,
    Related,
    Recallable,
}

/// An embedding model memories can be kept in.
#[derive(Debug, PartialEq)]
pub struct EmbeddingModel {
    /// The OpenRouter id, also what each stored vector is labelled with.
    pub id: &'static str,
    pub label: &'static str,
    pub dimensions: u32,
    /// USD per million input tokens on OpenRouter.
    pub usd_per_million: f64,
    pub thresholds: Thresholds,
    /// Takes several texts per call. With zero data retention on, OpenRouter
    /// refuses batches for some models, so those are sent one text at a time.
    pub batches: bool,
}

impl EmbeddingModel {
    /// The store score of `cut`'s cosine.
    pub fn score(&self, cut: Cut) -> f32 {
        let t = &self.thresholds;
        let cosine = match cut {
            Cut::Recall => t.recall,
            Cut::Duplicate => t.duplicate,
            Cut::Near => t.near,
            Cut::Related => t.related,
            Cut::Recallable => t.recallable,
        };
        1.0 - ((1.0 - cosine) / 2.0).sqrt()
    }
}

pub const GEMINI_EMBEDDING_2: EmbeddingModel = EmbeddingModel {
    id: "google/gemini-embedding-2",
    label: "Gemini Embedding 2",
    dimensions: 3072,
    usd_per_million: 0.20,
    thresholds: Thresholds {
        recall: 0.64,
        duplicate: 0.928,
        near: 0.858,
        related: 0.780,
        recallable: 0.58,
    },
    batches: false,
};

pub const TEXT_EMBEDDING_3_SMALL: EmbeddingModel = EmbeddingModel {
    id: LEGACY_MODEL,
    label: "OpenAI text-embedding-3-small",
    dimensions: 1536,
    usd_per_million: 0.02,
    thresholds: Thresholds {
        recall: 0.35,
        duplicate: 0.880,
        near: 0.748,
        related: 0.600,
        recallable: 0.22,
    },
    batches: true,
};

pub const TEXT_EMBEDDING_3_LARGE: EmbeddingModel = EmbeddingModel {
    id: "openai/text-embedding-3-large",
    label: "OpenAI text-embedding-3-large",
    dimensions: 3072,
    usd_per_million: 0.13,
    thresholds: Thresholds {
        recall: 0.34,
        duplicate: 0.867,
        near: 0.735,
        related: 0.586,
        recallable: 0.21,
    },
    batches: true,
};

pub const VOYAGE_4_LARGE: EmbeddingModel = EmbeddingModel {
    id: "mongodb/voyage-4-large",
    label: "Voyage 4 Large",
    dimensions: 1024,
    usd_per_million: 0.12,
    thresholds: Thresholds {
        recall: 0.37,
        // Estimated, not measured: OpenRouter refuses this model with zero data
        // retention on. The evaluation found its scores close to 3-small's.
        duplicate: 0.89,
        near: 0.76,
        related: 0.62,
        recallable: 0.24,
    },
    batches: true,
};

pub const EMBED_5_PRO: EmbeddingModel = EmbeddingModel {
    id: "cohere/embed-5-pro",
    label: "Cohere Embed 5 Pro",
    dimensions: 2048,
    usd_per_million: 0.12,
    thresholds: Thresholds {
        recall: 0.58,
        duplicate: 0.915,
        near: 0.832,
        related: 0.739,
        recallable: 0.50,
    },
    batches: true,
};

pub const QWEN3_EMBEDDING_8B: EmbeddingModel = EmbeddingModel {
    id: "qwen/qwen3-embedding-8b",
    label: "Qwen3 Embedding 8B",
    dimensions: 4096,
    usd_per_million: 0.01,
    thresholds: Thresholds {
        recall: 0.51,
        duplicate: 0.927,
        near: 0.823,
        related: 0.707,
        recallable: 0.41,
    },
    batches: true,
};

/// Every model a user can pick, the default first.
pub const MODELS: [&EmbeddingModel; 6] = [
    &GEMINI_EMBEDDING_2,
    &TEXT_EMBEDDING_3_SMALL,
    &TEXT_EMBEDDING_3_LARGE,
    &VOYAGE_4_LARGE,
    &EMBED_5_PRO,
    &QWEN3_EMBEDDING_8B,
];

/// A model and what embeds with it.
#[derive(Clone)]
pub struct Embedder {
    pub model: &'static EmbeddingModel,
    pub provider: Arc<dyn EmbeddingProvider>,
}

/// The models this server can embed with, its default and the model of
/// memories from before the model became a setting.
#[derive(Clone)]
pub struct Embedders {
    pub models: Vec<Embedder>,
    pub default: &'static EmbeddingModel,
    pub legacy: &'static EmbeddingModel,
}

/// Config inputs needed to rebuild [`Embedders`] live when OpenRouter OAuth
/// connects or disconnects.
#[derive(Clone, Default)]
pub struct EmbedderConfig {
    pub openai_key: Option<String>,
    pub embedding_model: Option<String>,
    pub routing: ProviderPreferences,
    pub model_routing: HashMap<Model, ProviderPreferences>,
}

impl EmbedderConfig {
    pub fn from_config(config: &Config) -> Self {
        Self {
            openai_key: config.openai_key.clone(),
            embedding_model: config.embedding_model.clone(),
            routing: config.routing.clone(),
            model_routing: config.model_routing(),
        }
    }

    fn routing_for(&self, id: &str) -> ProviderPreferences {
        self.model_routing
            .iter()
            .find(|(model, _)| model.name() == id)
            .map_or_else(|| self.routing.clone(), |(_, routing)| routing.clone())
    }
}

impl Embedders {
    /// No embedding providers configured yet (keyword/recency recall only until
    /// OpenRouter or an OpenAI API key is connected).
    pub fn empty() -> Self {
        Self {
            models: Vec::new(),
            default: &GEMINI_EMBEDDING_2,
            legacy: &TEXT_EMBEDDING_3_SMALL,
        }
    }

    /// Every model the config has a key for: OpenAI's through OpenAI when
    /// `openai_key` is set, every model through OpenRouter with `provider_key`.
    /// Returns an empty set when neither key is set so the server can run
    /// with ChatGPT OAuth alone until OpenRouter is connected.
    pub fn from_config(config: &Config) -> Result<Self> {
        Self::from_settings(
            &EmbedderConfig::from_config(config),
            config.provider_key.as_deref(),
        )
    }

    /// Builds embedders from [`EmbedderConfig`] and an active `openrouter_key`.
    pub fn from_settings(settings: &EmbedderConfig, openrouter_key: Option<&str>) -> Result<Self> {
        let mut models = Vec::new();

        for model in MODELS {
            let inner: Arc<dyn EmbeddingProvider> = match (
                model.id.strip_prefix("openai/"),
                &settings.openai_key,
                openrouter_key,
            ) {
                (Some(name), Some(openai_key), _) => Arc::new(OpenAIEmbedding::new(
                    Some(openai_key.clone()),
                    name.to_owned(),
                    None,
                )?),
                (_, _, Some(provider_key)) => Arc::new(RoutedEmbedding::new(
                    SecretString::from(provider_key),
                    model,
                    settings.routing_for(model.id),
                )?),
                _ => continue,
            };
            models.push(Embedder {
                model,
                provider: Arc::new(Labelled { inner, model }),
            });
        }

        if models.is_empty() {
            if let Some(id) = &settings.embedding_model
                && !MODELS.iter().any(|model| model.id == id)
            {
                let known: Vec<&str> = MODELS.iter().map(|model| model.id).collect();
                bail!("embedding_model {id} is not one of {}", known.join(", "));
            }

            return Ok(Self::empty());
        }

        let default = match &settings.embedding_model {
            Some(id) => id.as_str(),
            None if openrouter_key.is_some() => DEFAULT_MODEL,
            None => LEGACY_MODEL,
        };
        let Some(default) = models.iter().find(|e| e.model.id == default) else {
            let known: Vec<&str> = MODELS.iter().map(|model| model.id).collect();
            bail!(
                "embedding_model {default} is not one of {} with a key in the config",
                known.join(", ")
            );
        };

        Ok(Self {
            default: default.model,
            legacy: &TEXT_EMBEDDING_3_SMALL,
            models,
        })
    }

    /// Whether no embedding models are currently available.
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// The embedder for model `id`, if this server has it.
    pub fn get(&self, id: &str) -> Option<&Embedder> {
        self.models.iter().find(|e| e.model.id == id)
    }

    /// `get` for a model the server must have, such as one in the store.
    pub fn expect(&self, id: &str) -> Result<&Embedder> {
        self.get(id)
            .with_context(|| format!("no key in the config embeds with {id}"))
    }
}

/// A provider that labels its vectors with the catalog id, so OpenAI's
/// `text-embedding-3-small` and OpenRouter's `openai/text-embedding-3-small`
/// share them, and sends one text per call for a model that refuses batches.
struct Labelled {
    inner: Arc<dyn EmbeddingProvider>,
    model: &'static EmbeddingModel,
}

#[async_trait]
impl EmbeddingProvider for Labelled {
    async fn embed(&self, text: &str) -> flashmind::memory::Result<Vec<f32>> {
        self.inner.embed(text).await
    }

    async fn embed_batch(&self, texts: &[&str]) -> flashmind::memory::Result<Vec<Vec<f32>>> {
        if self.model.batches {
            return self.inner.embed_batch(texts).await;
        }

        let mut vectors = Vec::with_capacity(texts.len());

        for text in texts {
            vectors.push(self.inner.embed(text).await?);
        }

        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions as usize
    }

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn model(&self) -> &str {
        self.model.id
    }
}
