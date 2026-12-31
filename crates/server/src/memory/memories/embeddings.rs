//! The embedding models memories can be kept in, each with the cuts its scores need.
//!
//! Each model scores the same pair of texts differently (gemini-embedding-2 puts
//! unrelated memories at a cosine of about 0.5, text-embedding-3-small at about
//! 0.1), so every threshold is per model. A store score is `1 - L2 / 2` over unit
//! vectors; `Thresholds` holds cosines and `EmbeddingModel::score` turns one into
//! a store score.

use super::{google_embedding::GoogleEmbedding, routed_embedding::RoutedEmbedding};
use crate::{config::Config, protocol::RecallSensitivity};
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
    /// How the model wants a document and a search for it written.
    pub style: Style,
    /// Takes a PDF page itself as a document, through OpenRouter or Google.
    pub reads_pdf: bool,
}

/// The retrieval instructions each maker asks for. Documents only: memory
/// texts and their thresholds are tuned without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Gemini takes the task in the text; it has no `task_type`.
    Gemini,
    /// Qwen instructs the query and leaves the document as it is.
    Qwen,
    /// Voyage's prompts for retrieval.
    Voyage,
    /// Cohere takes the side as `input_type`.
    Cohere,
    /// OpenAI takes text as it is.
    Plain,
}

impl Style {
    /// `query` as a search for documents.
    pub fn query(self, query: &str) -> String {
        match self {
            Self::Gemini => format!("task: search result | query: {query}"),
            Self::Qwen => format!(
                "Instruct: Given a search query, retrieve passages of the user's documents \
                 that answer it\nQuery:{query}"
            ),
            Self::Voyage => {
                format!("Represent the query for retrieving supporting documents: {query}")
            }
            Self::Cohere | Self::Plain => query.to_owned(),
        }
    }

    /// `text` of the document `title` as something to find.
    pub fn document(self, title: &str, text: &str) -> String {
        match self {
            Self::Gemini => format!("title: {title} | text: {text}"),
            Self::Voyage => {
                format!("Represent the document for retrieval: {title}\n\n{text}")
            }
            Self::Qwen | Self::Cohere | Self::Plain => format!("{title}\n\n{text}"),
        }
    }

    /// The `input_type` the side goes out with, for a model that takes one.
    pub fn input_type(self, side: Side) -> Option<&'static str> {
        match (self, side) {
            (Self::Cohere, Side::Query) => Some("search_query"),
            (Self::Cohere, Side::Document) => Some("search_document"),
            _ => None,
        }
    }
}

/// Which side of a document search a text is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Query,
    Document,
}

/// Embeds one PDF page as it is, for a model that reads PDF.
#[async_trait]
pub trait PageEmbedding: Send + Sync {
    async fn embed_page(&self, pdf: &[u8]) -> flashmind::memory::Result<Vec<f32>>;
}

impl EmbeddingModel {
    fn cosine_score(cosine: f32) -> f32 {
        1.0 - ((1.0 - cosine) / 2.0).sqrt()
    }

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
        Self::cosine_score(cosine)
    }

    /// Store score a direct vector or entity-graph recall hit needs at `sensitivity`,
    /// or `None` when automatic recall is off. Interpolates along the model's calibrated
    /// linear scale between `recall` (0.64 Gemini / 0.35 3-small) and `related` (0.78 / 0.60).
    pub fn recall_score(&self, sensitivity: RecallSensitivity) -> Option<f32> {
        let t = &self.thresholds;
        let cosine = match sensitivity {
            RecallSensitivity::Off => return None,
            RecallSensitivity::Broad => t.recall,
            RecallSensitivity::Balanced | RecallSensitivity::Unknown => {
                t.recall + (t.related - t.recall) * (3.0 / 7.0)
            }
            RecallSensitivity::Strict => t.recall + (t.related - t.recall) * 0.6,
        };
        Some(Self::cosine_score(cosine))
    }

    /// Store score a rare-word keyword hit must reach when vector embeddings are active.
    pub fn keyword_recall_score(&self, sensitivity: RecallSensitivity) -> Option<f32> {
        let t = &self.thresholds;
        let cosine = match sensitivity {
            RecallSensitivity::Off => return None,
            RecallSensitivity::Broad => t.recallable,
            RecallSensitivity::Balanced | RecallSensitivity::Unknown => t.recall,
            RecallSensitivity::Strict => t.recall + (t.related - t.recall) * (3.0 / 7.0),
        };
        Some(Self::cosine_score(cosine))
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
    style: Style::Gemini,
    reads_pdf: true,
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
    style: Style::Plain,
    reads_pdf: false,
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
    style: Style::Plain,
    reads_pdf: false,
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
    style: Style::Voyage,
    reads_pdf: false,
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
    style: Style::Cohere,
    reads_pdf: false,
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
    style: Style::Qwen,
    reads_pdf: false,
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
    /// Set when the model reads PDF and is reached through OpenRouter or Google.
    pub pages: Option<Arc<dyn PageEmbedding>>,
    /// Reached with its maker's own key, not OpenRouter's.
    pub direct: bool,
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
    pub google_key: Option<SecretString>,
    pub embedding_model: Option<String>,
    pub routing: ProviderPreferences,
    pub model_routing: HashMap<Model, ProviderPreferences>,
}

impl EmbedderConfig {
    pub fn from_config(config: &Config) -> Self {
        Self {
            openai_key: config.openai_key.clone(),
            google_key: config.google_key.clone(),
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
    /// OpenRouter, a Google key or an OpenAI key is connected).
    pub fn empty() -> Self {
        Self {
            models: Vec::new(),
            default: &GEMINI_EMBEDDING_2,
            legacy: &TEXT_EMBEDDING_3_SMALL,
        }
    }

    /// Every model the config has a key for: OpenAI's through OpenAI when
    /// `openai_key` is set, Gemini's through Google when `google_key` is, every
    /// other through OpenRouter with `provider_key`.
    /// Returns an empty set when no key is set so the server can run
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
            let openai = model
                .id
                .strip_prefix("openai/")
                .zip(settings.openai_key.as_ref());
            let google = settings
                .google_key
                .as_ref()
                .and_then(|key| GoogleEmbedding::new(key.clone(), model));
            let mut pages: Option<Arc<dyn PageEmbedding>> = None;
            let mut direct = true;

            let inner: Arc<dyn EmbeddingProvider> = if let Some((name, key)) = openai {
                Arc::new(OpenAIEmbedding::new(
                    Some(key.clone()),
                    name.to_owned(),
                    None,
                )?)
            } else if let Some(google) = google {
                let google = Arc::new(google);

                if model.reads_pdf {
                    pages = Some(google.clone());
                }

                google
            } else if let Some(key) = openrouter_key {
                let routed = Arc::new(RoutedEmbedding::new(
                    SecretString::from(key),
                    model,
                    settings.routing_for(model.id),
                ));
                direct = false;

                if model.reads_pdf {
                    pages = Some(routed.clone());
                }

                routed
            } else {
                continue;
            };
            models.push(Embedder {
                model,
                provider: Arc::new(Labelled { inner, model }),
                pages,
                direct,
            });
        }

        if let Some(id) = &settings.embedding_model
            && !MODELS.iter().any(|model| model.id == id)
        {
            let known: Vec<&str> = MODELS.iter().map(|model| model.id).collect();
            bail!("embedding_model {id} is not one of {}", known.join(", "));
        }

        // A model the config names but no key serves gives way to one that is served, so
        // connecting or disconnecting a provider never leaves a server that cannot start.
        let served = |id: &str| models.iter().find(|e| e.model.id == id);
        let configured = settings.embedding_model.as_deref();
        let default = configured
            .and_then(served)
            .or_else(|| served(DEFAULT_MODEL))
            .or_else(|| served(LEGACY_MODEL))
            .or_else(|| models.first());
        let Some(default) = default else {
            return Ok(Self::empty());
        };

        if let Some(id) = configured
            && id != default.model.id
        {
            log::warn!(
                "nothing connected embeds with {id}; using {}",
                default.model.id
            );
        }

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
