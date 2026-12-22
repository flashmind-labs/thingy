//! Multi-provider LLM router dispatching ChatGPT plan models (`openai:<slug>`)
//! and OpenRouter models (`openrouter:<vendor>/<model>`), with live hot-swap
//! when either provider is connected or disconnected via OAuth.

use crate::agent::auth::chatgpt::ChatGptTokens;
use anyhow::anyhow;
use async_trait::async_trait;
use flashmind::llm::responses::{AccessTokenSource, ResponsesProvider};
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, Model, ModelCapabilities, ModelInfo,
    Provider, SttRequest, TtsRequest, Voice,
};
use futures::stream;
use secrecy::ExposeSecret;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

const CHATGPT_MODELS_URL: &str = "https://api.openai.com/v1/models";
const CHATGPT_MODELS_TIMEOUT: Duration = Duration::from_secs(15);

/// Model id prefix used for ChatGPT plan models in picker and settings.
pub const CHATGPT_MODEL_PREFIX: &str = "openai:";

#[derive(Clone)]
struct ChatGptSlot {
    tokens: Arc<ChatGptTokens>,
    provider: Arc<ResponsesProvider>,
}

/// Dispatches requests to the live OpenRouter and/or ChatGPT providers.
pub struct MultiProvider {
    openrouter: RwLock<Option<Arc<dyn LlmProvider>>>,
    chatgpt: RwLock<Option<ChatGptSlot>>,
    chatgpt_windows: RwLock<HashMap<String, u32>>,
    http: reqwest::Client,
}

impl Default for MultiProvider {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl MultiProvider {
    pub fn new(
        openrouter: Option<Arc<dyn LlmProvider>>,
        chatgpt_tokens: Option<Arc<ChatGptTokens>>,
    ) -> Self {
        let chatgpt = chatgpt_tokens.map(|tokens| {
            let provider = Arc::new(ResponsesProvider::new(tokens.clone()));
            ChatGptSlot { tokens, provider }
        });
        let http = thingy_proto::https::client()
            .timeout(CHATGPT_MODELS_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            openrouter: RwLock::new(openrouter),
            chatgpt: RwLock::new(chatgpt),
            chatgpt_windows: RwLock::default(),
            http,
        }
    }

    pub fn set_openrouter(&self, provider: Option<Arc<dyn LlmProvider>>) {
        *self
            .openrouter
            .write()
            .unwrap_or_else(PoisonError::into_inner) = provider;
    }

    pub fn set_chatgpt(&self, tokens: Option<Arc<ChatGptTokens>>) {
        let slot = tokens.map(|tokens| {
            let provider = Arc::new(ResponsesProvider::new(tokens.clone()));
            ChatGptSlot { tokens, provider }
        });
        *self.chatgpt.write().unwrap_or_else(PoisonError::into_inner) = slot;
        self.chatgpt_windows
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub fn has_openrouter(&self) -> bool {
        self.openrouter
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub fn has_chatgpt(&self) -> bool {
        self.chatgpt
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub fn chatgpt_tokens(&self) -> Option<Arc<ChatGptTokens>> {
        self.chatgpt
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|slot| slot.tokens.clone())
    }

    fn openrouter(&self) -> Option<Arc<dyn LlmProvider>> {
        self.openrouter
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn chatgpt(&self) -> Option<ChatGptSlot> {
        self.chatgpt
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Lists ChatGPT plan models with `openai:`-prefixed IDs and caches any
    /// `context_window` values returned by OpenAI.
    async fn list_chatgpt_models(&self, slot: &ChatGptSlot) -> Option<Vec<ModelInfo>> {
        let token = match slot.tokens.access_token().await {
            Ok(token) => token,
            Err(error) => {
                log::warn!("unable to get ChatGPT token for model list: {error:#}");
                return None;
            }
        };

        let response: Value = match self
            .http
            .get(CHATGPT_MODELS_URL)
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .and_then(|resp| resp.error_for_status())
        {
            Ok(resp) => resp.json().await.ok()?,
            Err(error) => {
                log::warn!("fetching ChatGPT models failed: {error:#}");
                return None;
            }
        };

        let models = parse_chatgpt_models(&response)?;
        let mut windows = self
            .chatgpt_windows
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        windows.clear();

        for info in &models {
            if let Some(window) = info.context_length
                && let Some(slug) = info.id.strip_prefix(CHATGPT_MODEL_PREFIX)
            {
                windows.insert(slug.to_owned(), window);
            }
        }

        Some(models)
    }
}

/// Parses OpenAI's `/v1/models` payload for ChatGPT plan usage, keeping
/// `visibility == "list"` in server order with `openai:<slug>` IDs.
pub(crate) fn parse_chatgpt_models(response: &Value) -> Option<Vec<ModelInfo>> {
    let capabilities = ModelCapabilities {
        tool_calling: true,
        images: true,
        documents: true,
        reasoning: true,
        ..Default::default()
    };
    let categories = capabilities.categories();
    let array = response.get("models")?.as_array()?;

    let models = array
        .iter()
        .filter_map(|entry| {
            if entry.get("visibility")?.as_str()? != "list" {
                return None;
            }
            let slug = entry.get("slug")?.as_str()?.trim();
            if slug.is_empty() {
                return None;
            }
            let display = entry
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(slug);
            let context_length = entry
                .get("context_window")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0);
            Some(ModelInfo {
                id: format!("{CHATGPT_MODEL_PREFIX}{slug}"),
                name: Some(format!("ChatGPT: {display}")),
                created_at: None,
                context_length,
                max_completion_tokens: None,
                capabilities,
                categories: categories.clone(),
                pricing: Default::default(),
                image: Default::default(),
            })
        })
        .collect();

    Some(models)
}

#[async_trait]
impl LlmProvider for MultiProvider {
    fn name(&self) -> &str {
        if self.has_openrouter() {
            "openrouter"
        } else if self.has_chatgpt() {
            "openai"
        } else {
            "unconfigured"
        }
    }

    fn provider(&self) -> Provider {
        if self.has_openrouter() {
            Provider::OpenRouter
        } else {
            Provider::OpenAi
        }
    }

    fn supports_native_context(&self, request: &CompletionRequest) -> bool {
        match request.model.provider {
            Provider::OpenAi => self
                .chatgpt()
                .is_some_and(|slot| slot.provider.supports_native_context(request)),
            _ => self
                .openrouter()
                .is_some_and(|provider| provider.supports_native_context(request)),
        }
    }

    async fn context_window(&self, model: &Model) -> Option<u32> {
        match model.provider {
            Provider::OpenAi => self
                .chatgpt_windows
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(model.name())
                .copied(),
            _ => match self.openrouter() {
                Some(provider) => provider.context_window(model).await,
                None => None,
            },
        }
    }

    async fn capabilities(&self, model: &Model) -> ModelCapabilities {
        match model.provider {
            Provider::OpenAi => match self.chatgpt() {
                Some(slot) => slot.provider.capabilities(model).await,
                None => ModelCapabilities::default(),
            },
            _ => match self.openrouter() {
                Some(provider) => provider.capabilities(model).await,
                None => ModelCapabilities::default(),
            },
        }
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let openrouter = self.openrouter();
        let chatgpt = self.chatgpt();

        let (or_models, cg_models) = tokio::join!(
            async {
                match openrouter {
                    Some(provider) => provider.list_models().await,
                    None => None,
                }
            },
            async {
                match chatgpt {
                    Some(slot) => self.list_chatgpt_models(&slot).await,
                    None => None,
                }
            }
        );

        match (cg_models, or_models) {
            (None, None) => None,
            (Some(cg), None) => Some(cg),
            (None, Some(or)) => Some(or),
            (Some(mut cg), Some(or)) => {
                cg.extend(or);
                Some(cg)
            }
        }
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        match request.model.provider {
            Provider::OpenAi => match self.chatgpt() {
                Some(slot) => slot.provider.complete(request),
                None => Box::pin(stream::once(async {
                    Err(anyhow!(
                        "ChatGPT is not connected. Connect ChatGPT in Settings > Models."
                    ))
                })),
            },
            _ => match self.openrouter() {
                Some(provider) => provider.complete(request),
                None => Box::pin(stream::once(async {
                    Err(anyhow!(
                        "OpenRouter is not connected. Connect OpenRouter or ChatGPT in Settings > Models."
                    ))
                })),
            },
        }
    }

    fn text_to_speech(&self, request: TtsRequest) -> CompletionStream {
        match self.openrouter() {
            Some(provider) => provider.text_to_speech(request),
            None => Box::pin(stream::once(async {
                Err(anyhow!("No speech provider is configured."))
            })),
        }
    }

    fn transcribe(&self, request: SttRequest) -> CompletionStream {
        match self.openrouter() {
            Some(provider) => provider.transcribe(request),
            None => Box::pin(stream::once(async {
                Err(anyhow!("No transcription provider is configured."))
            })),
        }
    }

    async fn list_voices(&self, model: &str) -> Option<Vec<Voice>> {
        match self.openrouter() {
            Some(provider) => provider.list_voices(model).await,
            None => None,
        }
    }

    fn update_routing(&self, routing: &HashMap<String, String>) {
        if let Some(provider) = self.openrouter() {
            provider.update_routing(routing);
        }
    }
}
