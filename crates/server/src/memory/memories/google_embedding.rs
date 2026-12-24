//! Gemini embeddings straight from Google, on the server's own Gemini API key.
//!
//! The model is the one OpenRouter serves under the same id, so a memory
//! embedded through either is found through the other.

use super::{
    embeddings::{EmbeddingModel, PageEmbedding},
    routed_embedding::{EmbeddingHttp, current_caller, record_call},
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    memory::{EmbeddingProvider, FlashmemError, Result},
    types::TokenUsage,
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

const BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
/// What the catalog id of a model Google makes starts with.
const VENDOR: &str = "google/";

/// One Gemini model's embeddings through Google.
pub(crate) struct GoogleEmbedding {
    http: EmbeddingHttp,
    base_url: String,
    key: SecretString,
    model: &'static EmbeddingModel,
    /// Google's own name for `model`.
    name: &'static str,
}

impl GoogleEmbedding {
    /// Embeds with `model` on `key`; `None` for a model Google does not make.
    pub(crate) fn new(key: SecretString, model: &'static EmbeddingModel) -> Option<Self> {
        Some(Self {
            http: EmbeddingHttp::new("Google"),
            base_url: BASE_URL.to_owned(),
            key,
            model,
            name: model.id.strip_prefix(VENDOR)?,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_base_url(self, base_url: String) -> Self {
        Self { base_url, ..self }
    }

    /// The vector of `part`. Google merges the parts of one content into one
    /// vector, so each text goes in a call of its own.
    async fn call(&self, part: Value) -> Result<Vec<f32>> {
        let url = format!("{}/models/{}:embedContent", self.base_url, self.name);
        let body = json!({ "content": { "parts": [part] } });
        let reply: Reply = self
            .http
            .send(|http| {
                http.post(&url)
                    .header("x-goog-api-key", self.key.expose_secret())
                    .json(&body)
            })
            .await?;
        let read = reply.usage.unwrap_or_default().prompt_tokens;
        let tokens = TokenUsage {
            provider: Some("Google".to_owned()),
            prompt_tokens: read,
            total_tokens: read,
            ..TokenUsage::default()
        };

        record_call(current_caller(), self.model, tokens, None);

        if reply.embedding.values.len() != self.dimensions() {
            return Err(FlashmemError::Memory(format!(
                "Google returned {} numbers for a vector of {}",
                reply.embedding.values.len(),
                self.dimensions(),
            )));
        }

        Ok(reply.embedding.values)
    }
}

#[derive(Deserialize)]
struct Reply {
    embedding: Vector,
    #[serde(default, rename = "usageMetadata")]
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Vector {
    values: Vec<f32>,
}

#[derive(Deserialize, Default)]
struct Usage {
    #[serde(default, rename = "promptTokenCount")]
    prompt_tokens: u32,
}

#[async_trait]
impl PageEmbedding for GoogleEmbedding {
    async fn embed_page(&self, pdf: &[u8]) -> Result<Vec<f32>> {
        let data = STANDARD.encode(pdf);
        self.call(json!({ "inline_data": { "mime_type": "application/pdf", "data": data } }))
            .await
    }
}

#[async_trait]
impl EmbeddingProvider for GoogleEmbedding {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        self.call(json!({ "text": text })).await
    }

    async fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(texts.len());

        for text in texts {
            vectors.push(self.embed(text).await?);
        }

        Ok(vectors)
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions as usize
    }

    fn name(&self) -> &str {
        "google"
    }

    fn model(&self) -> &str {
        self.model.id
    }
}

#[cfg(test)]
#[path = "../../tests/memory_google_embedding.rs"]
mod tests;
