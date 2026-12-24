//! Embeddings through OpenRouter with the provider routing the user saved
//! for the model, else the server's, and each call kept with the provider
//! that served it.
//!
//! The embedding trait names no user, so the store's memory calls run
//! inside [`embedding_for`], which says whose they are.

use super::embeddings::{EmbeddingModel, PageEmbedding};
use crate::agent::metering::current_work;
use crate::{
    agent::{metering::CallUsage, routing},
    store::Store,
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    memory::{EmbeddingProvider, FlashmemError},
    types::{ProviderPreferences, TokenUsage},
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{future::Future, sync::OnceLock, time::Duration};

const URL: &str = "https://openrouter.ai/api/v1/embeddings";
const TIMEOUT: Duration = Duration::from_secs(60);
/// Tries per call; a rate limit or a server error is tried again.
const TRIES: u32 = 3;

tokio::task_local! {
    /// Whose memories the embedding calls in this task are for.
    static EMBEDDING_FOR: Caller;
    /// The `input_type` the calls in this task go out with.
    static INPUT_TYPE: &'static str;
}

/// Runs `work` with its embedding calls sent as `input_type`, when there is one.
pub(crate) async fn as_input<F: Future>(input_type: Option<&'static str>, work: F) -> F::Output {
    match input_type {
        Some(input_type) => INPUT_TYPE.scope(input_type, work).await,
        None => work.await,
    }
}

/// The user embedding calls are for, and the store their routing and
/// usage are in.
#[derive(Clone)]
pub(super) struct Caller {
    user: String,
    store: Store,
}

/// Runs `work` with its embedding calls routed and counted for `user`.
pub(crate) async fn embedding_for<F: Future>(user: &str, store: &Store, work: F) -> F::Output {
    let caller = Caller {
        user: user.to_owned(),
        store: store.clone(),
    };
    EMBEDDING_FOR.scope(caller, work).await
}

/// One model's embeddings through OpenRouter.
pub(crate) struct RoutedEmbedding {
    http: EmbeddingHttp,
    key: SecretString,
    model: &'static EmbeddingModel,
    /// The server's routing for the model, which a user's saved routing
    /// replaces and fills what it leaves out from.
    defaults: ProviderPreferences,
}

impl RoutedEmbedding {
    pub(crate) fn new(
        key: SecretString,
        model: &'static EmbeddingModel,
        defaults: ProviderPreferences,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            http: EmbeddingHttp::new("OpenRouter"),
            key,
            model,
            defaults,
        })
    }

    /// The routing a call for `caller` goes out with.
    async fn routing(&self, caller: Option<&Caller>) -> ProviderPreferences {
        let Some(caller) = caller else {
            return self.defaults.clone();
        };

        routing::resolve(
            &caller.store,
            Some(&caller.user),
            self.model.id,
            Some(self.defaults.clone()),
            &self.defaults,
        )
        .await
        .unwrap_or_else(|| self.defaults.clone())
    }

    /// The vectors of `input`, which holds `count` things to embed.
    async fn call(&self, input: Value, count: usize) -> flashmind::memory::Result<Vec<Vec<f32>>> {
        let caller = current_caller();
        let routing = self.routing(caller.as_ref()).await;
        let mut body = request_body(
            self.model.id,
            &[],
            &routing,
            caller.as_ref().map(|caller| caller.user.as_str()),
        );
        body["input"] = input;

        if let Ok(input_type) = INPUT_TYPE.try_with(|input_type| *input_type) {
            body["input_type"] = json!(input_type);
        }

        let mut reply: Reply = self
            .http
            .send(|http| {
                http.post(URL)
                    .bearer_auth(self.key.expose_secret())
                    .json(&body)
            })
            .await?;

        self.record(caller, &reply);

        if reply.data.len() != count {
            return Err(FlashmemError::Memory(format!(
                "OpenRouter returned {} embeddings for {count} inputs",
                reply.data.len(),
            )));
        }

        reply.data.sort_by_key(|vector| vector.index);
        Ok(reply
            .data
            .into_iter()
            .map(|vector| vector.embedding)
            .collect())
    }

    /// Keeps the call for `caller` with the provider that served it.
    fn record(&self, caller: Option<Caller>, reply: &Reply) {
        let usage = reply.usage.clone().unwrap_or_default();
        let tokens = TokenUsage {
            provider: reply.provider.clone(),
            response_model: reply.model.clone(),
            prompt_tokens: usage.prompt_tokens,
            total_tokens: usage.total_tokens.unwrap_or(usage.prompt_tokens),
            ..TokenUsage::default()
        };
        record_call(caller, self.model, tokens, usage.cost);
    }
}

/// The client of one embeddings API, built on the first call.
pub(super) struct EmbeddingHttp {
    client: OnceLock<reqwest::Client>,
    /// Who answers, as errors name them.
    api: &'static str,
}

impl EmbeddingHttp {
    pub(super) fn new(api: &'static str) -> Self {
        Self {
            client: OnceLock::new(),
            api,
        }
    }

    fn client(&self) -> flashmind::memory::Result<&reqwest::Client> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }

        let client = thingy_proto::https::client()
            .timeout(TIMEOUT)
            .build()
            .map_err(|error| FlashmemError::Memory(format!("no HTTP client: {error}")))?;
        Ok(self.client.get_or_init(|| client))
    }

    /// Sends `request`, again after a rate limit or a server error, and reads its answer.
    pub(super) async fn send<T: DeserializeOwned>(
        &self,
        request: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    ) -> flashmind::memory::Result<T> {
        let api = self.api;
        let client = self.client()?;
        let mut wait = Duration::from_secs(1);

        for attempt in 1..=TRIES {
            let retry = match request(client).send().await {
                Ok(response) if response.status().is_success() => {
                    return response.json::<T>().await.map_err(|error| {
                        FlashmemError::Memory(format!("unreadable {api} embeddings: {error}"))
                    });
                }
                Ok(response) => {
                    let status = response.status();
                    let text = response.text().await.unwrap_or_default();
                    let error = format!("{api} embeddings error {status}: {text}");

                    if !(status.as_u16() == 429 || status.is_server_error()) || attempt == TRIES {
                        return Err(FlashmemError::Memory(error));
                    }

                    error
                }
                Err(error) if attempt == TRIES => {
                    return Err(FlashmemError::Memory(format!(
                        "{api} embeddings unreachable: {error}"
                    )));
                }
                Err(error) => error.to_string(),
            };

            log::warn!("embedding call failed, trying again: {retry}");
            tokio::time::sleep(wait).await;
            wait *= 2;
        }

        Err(FlashmemError::Memory(format!("{api} embeddings failed")))
    }
}

/// Who the embedding calls in this task are for, if the task says.
pub(super) fn current_caller() -> Option<Caller> {
    EMBEDDING_FOR.try_with(Caller::clone).ok()
}

/// Keeps an embedding call for `caller`; one with no `cost` counts at the list price.
pub(super) fn record_call(
    caller: Option<Caller>,
    model: &EmbeddingModel,
    tokens: TokenUsage,
    cost: Option<f64>,
) {
    let Some(Caller { user, store }) = caller else {
        return;
    };

    let call = CallUsage {
        model: model.id.to_owned(),
        cost: cost.unwrap_or_else(|| {
            f64::from(tokens.prompt_tokens) * model.usd_per_million / 1_000_000.0
        }),
        tokens,
        charge: None,
        job: None,
        agent: current_work().agent,
    };
    log::info!(
        "embedding call served; provider={} model={} user={user}",
        call.tokens.provider.as_deref().unwrap_or("unknown"),
        call.model,
    );

    tokio::spawn(async move {
        if let Err(error) = store.add_token_usage(&user, &call).await {
            log::warn!("unable to save embedding usage: {error}");
        }

        if let Err(error) = store.add_model_call(&user, &call).await {
            log::warn!("unable to save the embedding call: {error}");
        }
    });
}

/// The body of an embeddings call: `texts` for `model`, routed by `routing`.
pub(crate) fn request_body(
    model: &str,
    texts: &[&str],
    routing: &ProviderPreferences,
    user: Option<&str>,
) -> Value {
    let mut body = json!({ "model": model, "input": texts, "provider": routing });

    if let Some(user) = user {
        body["user"] = json!(user);
    }

    body
}

#[derive(Deserialize)]
struct Reply {
    data: Vec<Vector>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize)]
struct Vector {
    embedding: Vec<f32>,
    #[serde(default)]
    index: usize,
}

#[derive(Deserialize, Clone, Default)]
struct Usage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    total_tokens: Option<u32>,
    /// USD, when OpenRouter says.
    #[serde(default)]
    cost: Option<f64>,
}

#[async_trait]
impl PageEmbedding for RoutedEmbedding {
    async fn embed_page(&self, pdf: &[u8]) -> flashmind::memory::Result<Vec<f32>> {
        // OpenRouter takes a PDF only as a `data:` URL in an `image_url` part.
        let url = format!("data:application/pdf;base64,{}", STANDARD.encode(pdf));
        let input = json!([{ "content": [{ "type": "image_url", "image_url": { "url": url } }] }]);

        self.call(input, 1)
            .await?
            .pop()
            .ok_or_else(|| FlashmemError::Memory("OpenRouter returned no embedding".to_owned()))
    }
}

#[async_trait]
impl EmbeddingProvider for RoutedEmbedding {
    async fn embed(&self, text: &str) -> flashmind::memory::Result<Vec<f32>> {
        self.embed_batch(&[text])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| FlashmemError::Memory("OpenRouter returned no embedding".to_owned()))
    }

    async fn embed_batch(&self, texts: &[&str]) -> flashmind::memory::Result<Vec<Vec<f32>>> {
        self.call(json!(texts), texts.len()).await
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions as usize
    }

    fn name(&self) -> &str {
        "openrouter"
    }

    fn model(&self) -> &str {
        self.model.id
    }
}

#[cfg(test)]
#[path = "../../tests/memory_routed_embedding.rs"]
mod tests;
