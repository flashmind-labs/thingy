//! Multi-provider LLM router dispatching ChatGPT plan models (`openai:<slug>`)
//! and OpenRouter models (`openrouter:<vendor>/<model>`), with live hot-swap
//! when either provider is connected or disconnected via OAuth.

use crate::agent::auth::chatgpt::ChatGptTokens;
use crate::agent::metering::billed_user;
use crate::protocol::SharedUse;
use crate::store::{Access, Seat};
use anyhow::anyhow;
use async_trait::async_trait;
use flashmind::llm::responses::{AccessTokenSource, ResponsesProvider};
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, Model, ModelCapabilities, ModelInfo,
    Provider, ReasoningLevel, SttRequest, TtsRequest, Voice,
};
use futures::stream;
use secrecy::ExposeSecret;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

const CHATGPT_MODELS_URL: &str = "https://api.openai.com/v1/models";
const CHATGPT_MODELS_TIMEOUT: Duration = Duration::from_secs(15);

/// Why a completion could not start. Each is shown to the user as it is, so it says
/// what to do.
pub(crate) const CHATGPT_NOT_CONNECTED: &str =
    "ChatGPT is not connected. Connect ChatGPT in Settings > Models.";
pub(crate) const OPENROUTER_CHAT_OFF: &str = "OpenRouter is turned off for chat. Pick a ChatGPT model, or allow OpenRouter in Settings > Models.";
pub(crate) const OPENROUTER_NOT_CONNECTED: &str =
    "OpenRouter is not connected. Connect OpenRouter or ChatGPT in Settings > Models.";

/// What a member without a model is told: the server's OpenRouter is not theirs to connect.
pub(crate) const MEMBER_NEEDS_CHATGPT: &str =
    "Connect your ChatGPT account in Settings > Models to chat on this server.";
pub(crate) const OPENROUTER_NOT_SHARED: &str =
    "This server does not share OpenRouter for chats. Pick a ChatGPT model.";
/// A call that names nobody cannot run: it would spend someone's plan without asking whose.
const NO_CALLER: &str = "This model call names no account, so it was not made.";

/// Model id prefix used for ChatGPT plan models in picker and settings.
pub const CHATGPT_MODEL_PREFIX: &str = "openai:";

#[derive(Clone)]
struct ChatGptSlot {
    tokens: Arc<ChatGptTokens>,
    provider: Arc<ResponsesProvider>,
}

/// Dispatches requests to the live OpenRouter provider and the caller's own ChatGPT. The one
/// place that decides whose sign-in a completion runs on, from the user its request names.
pub struct MultiProvider {
    access: Arc<Access>,
    openrouter: RwLock<Option<Arc<dyn LlmProvider>>>,
    /// Whether completions may run on OpenRouter; speech may either way.
    openrouter_chat: AtomicBool,
    /// Each person's ChatGPT sign-in; nobody's calls run on another's.
    chatgpt: RwLock<HashMap<Seat, ChatGptSlot>>,
    chatgpt_windows: RwLock<HashMap<String, u32>>,
    http: reqwest::Client,
}

impl ChatGptSlot {
    fn new(tokens: Arc<ChatGptTokens>) -> Self {
        let provider = Arc::new(ResponsesProvider::new(tokens.clone()));
        Self { tokens, provider }
    }
}

impl Default for MultiProvider {
    fn default() -> Self {
        Self::new(Arc::default(), None, None)
    }
}

impl MultiProvider {
    /// `chatgpt_tokens` are the admin's; members' are set with [`Self::set_chatgpt`].
    pub fn new(
        access: Arc<Access>,
        openrouter: Option<Arc<dyn LlmProvider>>,
        chatgpt_tokens: Option<Arc<ChatGptTokens>>,
    ) -> Self {
        let chatgpt = chatgpt_tokens
            .map(|tokens| (Seat::Admin, ChatGptSlot::new(tokens)))
            .into_iter()
            .collect();
        let http = thingy_proto::https::client()
            .timeout(CHATGPT_MODELS_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            access,
            openrouter: RwLock::new(openrouter),
            openrouter_chat: AtomicBool::new(true),
            chatgpt: RwLock::new(chatgpt),
            chatgpt_windows: RwLock::default(),
            http,
        }
    }

    pub fn set_openrouter(&self, provider: Option<Arc<dyn LlmProvider>>) {
        *crate::write(&self.openrouter) = provider;
    }

    pub fn set_chatgpt(&self, seat: &Seat, tokens: Option<Arc<ChatGptTokens>>) {
        let mut slots = crate::write(&self.chatgpt);

        match tokens {
            Some(tokens) => slots.insert(seat.clone(), ChatGptSlot::new(tokens)),
            None => slots.remove(seat),
        };
    }

    pub fn has_openrouter(&self) -> bool {
        crate::read(&self.openrouter).is_some()
    }

    /// Lets completions run on OpenRouter, or keeps them off it.
    pub fn set_openrouter_chat(&self, allowed: bool) {
        self.openrouter_chat.store(allowed, Ordering::Relaxed);
    }

    /// Whether the owner lets completions run on OpenRouter, connected or not.
    pub fn openrouter_chat(&self) -> bool {
        self.openrouter_chat.load(Ordering::Relaxed)
    }

    /// Whether completions for `seat` can run on OpenRouter: it is connected, allowed, and
    /// shared when the seat is a member's.
    pub fn chats_on_openrouter(&self, seat: &Seat) -> bool {
        self.openrouter_for_chat(seat).is_some()
    }

    pub fn has_chatgpt(&self, seat: &Seat) -> bool {
        crate::read(&self.chatgpt).contains_key(seat)
    }

    pub fn chatgpt_tokens(&self, seat: &Seat) -> Option<Arc<ChatGptTokens>> {
        self.chatgpt(seat).map(|slot| slot.tokens)
    }

    fn openrouter(&self) -> Option<Arc<dyn LlmProvider>> {
        crate::read(&self.openrouter).clone()
    }

    /// OpenRouter for `seat`'s completions; `None` while the owner keeps them off it.
    fn openrouter_for_chat(&self, seat: &Seat) -> Option<Arc<dyn LlmProvider>> {
        let shared = *seat == Seat::Admin || self.access.is_shared(SharedUse::ChatModels);

        self.openrouter()
            .filter(|_| shared && self.openrouter_chat())
    }

    fn chatgpt(&self, seat: &Seat) -> Option<ChatGptSlot> {
        crate::read(&self.chatgpt).get(seat).cloned()
    }

    /// Whose sign-in `request` runs on.
    fn seat_of(&self, request: &CompletionRequest) -> Option<Seat> {
        request.user.as_deref().map(|user| self.access.seat(user))
    }

    /// Lists ChatGPT plan models with `openai:`-prefixed IDs and caches any
    /// context windows returned by OpenAI.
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
        let mut windows = crate::write(&self.chatgpt_windows);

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
            let raw_display = entry
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(slug);
            let display = readable_model_name(raw_display);
            // `context_window` is only the size OpenAI's own apps default to; a request
            // may fill `max_context_window`.
            let context_length = entry
                .get("max_context_window")
                .or_else(|| entry.get("context_window"))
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

/// Known brand and acronym spellings, matching Beep's `display_name`.
const MODEL_WORDS: &[(&str, &str)] = &[
    ("claude", "Claude"),
    ("cli", "CLI"),
    ("codestral", "Codestral"),
    ("deepseek", "DeepSeek"),
    ("fim", "FIM"),
    ("gemini", "Gemini"),
    ("glm", "GLM"),
    ("gpt", "GPT"),
    ("grok", "Grok"),
    ("kimi", "Kimi"),
    ("llama", "Llama"),
    ("minimax", "MiniMax"),
    ("mistral", "Mistral"),
    ("ocr", "OCR"),
    ("openai", "OpenAI"),
    ("oss", "OSS"),
    ("qwen", "Qwen"),
    ("tts", "TTS"),
    ("vl", "VL"),
    ("zai", "Z.ai"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameJoin {
    Nothing,
    Version,
    Date,
}

impl NameJoin {
    fn after(part: &str) -> Self {
        let digits = part.bytes().rev().take_while(u8::is_ascii_digit).count();

        if digits == part.len() && (digits >= 4 || part.starts_with('0')) {
            return Self::Date;
        }

        if (1..=2).contains(&digits) && !part[..part.len() - digits].ends_with('.') {
            return Self::Version;
        }

        Self::Nothing
    }
}

/// Formats a ChatGPT model display name or slug into a readable title like Beep:
/// `"GPT-6.3-Astra"` -> `"GPT 6.3 Astra"`, `"gpt-6-1-terra"` -> `"GPT 6.1 Terra"`.
fn readable_model_name(model: &str) -> String {
    let parts: Vec<&str> = model
        .split(['-', '_', ' '])
        .filter(|part| !part.is_empty())
        .collect();

    let mut words: Vec<String> = Vec::with_capacity(parts.len());
    let mut joins = NameJoin::Nothing;

    for part in parts {
        let short_number = part.len() <= 2 && part.bytes().all(|b| b.is_ascii_digit());

        if short_number
            && joins != NameJoin::Nothing
            && let Some(last) = words.last_mut()
        {
            last.push(match joins {
                NameJoin::Date => '-',
                _ => '.',
            });
            last.push_str(part);
            continue;
        }

        joins = NameJoin::after(part);
        words.push(format_model_word(part));
    }

    if words.is_empty() {
        return model.to_owned();
    }

    words.join(" ")
}

fn format_model_word(part: &str) -> String {
    let lower = part.to_ascii_lowercase();

    if let Some((_, known)) = MODEL_WORDS.iter().find(|(word, _)| *word == lower) {
        return (*known).to_owned();
    }

    if let Some((brand, known)) = MODEL_WORDS.iter().find(|(word, _)| lower.starts_with(word))
        && lower[brand.len()..].starts_with(|c: char| c.is_ascii_digit())
    {
        return format!("{known}{}", &part[brand.len()..]);
    }

    if is_model_size(&lower) {
        return lower.to_ascii_uppercase();
    }

    if let Some(letter) = model_letter_version(&lower) {
        return match letter {
            'o' => lower,
            _ => lower.to_ascii_uppercase(),
        };
    }

    let mut chars = part.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn is_model_size(word: &str) -> bool {
    let body = word.strip_prefix('a').unwrap_or(word);
    let Some(number) = body.strip_suffix(['b', 'm', 'k']) else {
        return false;
    };
    number.starts_with(|c: char| c.is_ascii_digit())
        && number.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

fn model_letter_version(word: &str) -> Option<char> {
    let mut chars = word.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = chars.as_str();
    (rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    .then_some(letter)
}

#[async_trait]
impl LlmProvider for MultiProvider {
    fn name(&self) -> &str {
        if self.chats_on_openrouter(&Seat::Admin) {
            "openrouter"
        } else if self.has_chatgpt(&Seat::Admin) {
            "openai"
        } else {
            "unconfigured"
        }
    }

    fn provider(&self) -> Provider {
        if self.chats_on_openrouter(&Seat::Admin) {
            Provider::OpenRouter
        } else {
            Provider::OpenAi
        }
    }

    fn supports_native_context(&self, request: &CompletionRequest) -> bool {
        match request.model.provider {
            Provider::OpenAi => self
                .seat_of(request)
                .and_then(|seat| self.chatgpt(&seat))
                .is_some_and(|slot| slot.provider.supports_native_context(request)),
            _ => self
                .openrouter()
                .is_some_and(|provider| provider.supports_native_context(request)),
        }
    }

    async fn context_window(&self, model: &Model) -> Option<u32> {
        match model.provider {
            Provider::OpenAi => crate::read(&self.chatgpt_windows)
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
            // What a model can do is the same on every plan.
            Provider::OpenAi => {
                let slot = crate::read(&self.chatgpt).values().next().cloned();

                match slot {
                    Some(slot) => slot.provider.capabilities(model).await,
                    None => ModelCapabilities::default(),
                }
            }
            _ => match self.openrouter() {
                Some(provider) => provider.capabilities(model).await,
                None => ModelCapabilities::default(),
            },
        }
    }

    /// The models of the user the task is billed to, else the admin's.
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let seat = billed_user().map_or(Seat::Admin, |user| self.access.seat(&user));
        let openrouter = self.openrouter_for_chat(&seat);
        let chatgpt = self.chatgpt(&seat);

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
            (Some(mut cg), Some(or)) => {
                cg.extend(or);
                Some(cg)
            }
            (cg, or) => cg.or(or),
        }
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        let Some(seat) = self.seat_of(&request) else {
            log::error!("model call with no user refused; model={}", request.model);
            return Box::pin(stream::once(async { Err(anyhow!(NO_CALLER)) }));
        };

        match request.model.provider {
            Provider::OpenAi => match self.chatgpt(&seat) {
                Some(slot) => {
                    // Low is the least a ChatGPT plan model thinks; OpenRouter maps levels itself.
                    if request.reasoning == ReasoningLevel::Minimal {
                        request.reasoning = ReasoningLevel::Low;
                    }

                    slot.provider.complete(request)
                }
                None => Box::pin(stream::once(async { Err(anyhow!(CHATGPT_NOT_CONNECTED)) })),
            },
            _ => match self.openrouter_for_chat(&seat) {
                Some(provider) => provider.complete(request),
                None if seat != Seat::Admin => {
                    let why = match self.has_chatgpt(&seat) {
                        true => OPENROUTER_NOT_SHARED,
                        false => MEMBER_NEEDS_CHATGPT,
                    };
                    Box::pin(stream::once(async move { Err(anyhow!(why)) }))
                }
                None if self.has_openrouter() => {
                    Box::pin(stream::once(async { Err(anyhow!(OPENROUTER_CHAT_OFF)) }))
                }
                None => Box::pin(stream::once(async {
                    Err(anyhow!(OPENROUTER_NOT_CONNECTED))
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
