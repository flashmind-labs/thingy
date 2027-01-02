//! Multi-provider LLM router dispatching ChatGPT plan models (`openai:<slug>`), Grok
//! subscription models (`grok:<model>`) and OpenRouter models
//! (`openrouter:<vendor>/<model>`), with live hot-swap when one is connected or
//! disconnected via OAuth.

use crate::agent::auth::{chatgpt::ChatGptTokens, grok, grok::GrokTokens};
use crate::agent::direct::DirectService;
use crate::agent::metering::billed_user;
use crate::protocol::SharedUse;
use crate::store::{Access, Seat};
use anyhow::anyhow;
use async_trait::async_trait;
use flashmind::llm::responses::ResponsesProvider;
use flashmind::types::llm::ImageModelCapabilities;
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, Model, ModelCapabilities, ModelInfo,
    ModelPricing, Provider, ReasoningLevel, SttRequest, TtsRequest, Voice,
};
use futures::{StreamExt, future::join_all, stream};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::time::timeout;

const PLAN_MODELS_TIMEOUT: Duration = Duration::from_secs(15);
/// Startup and the model pickers wait for a service's list no longer than this.
const DIRECT_MODELS_TIMEOUT: Duration = Duration::from_secs(10);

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

pub(crate) const GROK_PLAN_REFUSED: &str =
    "xAI does not let this Grok subscription be used here. Pick another model in the chat.";
pub(crate) const GROK_LIMIT_REACHED: &str =
    "Your Grok plan usage limit was reached. Try again later or pick another model.";

/// Model id prefix used for ChatGPT plan models in picker and settings.
pub const CHATGPT_MODEL_PREFIX: &str = "openai:";
/// Model id prefix of Grok subscription models.
pub const GROK_MODEL_PREFIX: &str = "grok:";
const GROK_PROVIDER: &str = "grok";

/// A person's own plan, which their chats run on with their own sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    ChatGpt,
    Grok,
}

impl Plan {
    pub(crate) fn of(model: &Model) -> Option<Self> {
        match &model.provider {
            Provider::OpenAi => Some(Self::ChatGpt),
            Provider::Custom(name) if name == GROK_PROVIDER => Some(Self::Grok),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ChatGpt => "ChatGPT",
            Self::Grok => "Grok",
        }
    }

    pub(crate) fn model_prefix(self) -> &'static str {
        match self {
            Self::ChatGpt => CHATGPT_MODEL_PREFIX,
            Self::Grok => GROK_MODEL_PREFIX,
        }
    }

    pub(crate) fn not_connected(self) -> &'static str {
        match self {
            Self::ChatGpt => CHATGPT_NOT_CONNECTED,
            Self::Grok => "Grok is not connected. Connect Grok in Settings > Models.",
        }
    }
}

/// What a failed Grok call tells the user, when it is the plan that refused it.
pub(crate) const GROK_REFUSALS: [&str; 2] = [GROK_PLAN_REFUSED, GROK_LIMIT_REACHED];

#[derive(Clone)]
struct ChatGptSlot {
    tokens: Arc<ChatGptTokens>,
    provider: Arc<ResponsesProvider>,
}

#[derive(Clone)]
struct GrokSlot {
    tokens: Arc<GrokTokens>,
    provider: Arc<ResponsesProvider>,
}

/// Dispatches requests to the live OpenRouter and direct providers and the caller's own
/// ChatGPT. The one place that decides whose sign-in a completion runs on, from the user its
/// request names.
pub struct MultiProvider {
    access: Arc<Access>,
    openrouter: RwLock<Option<Arc<dyn LlmProvider>>>,
    /// Whether completions may run on OpenRouter; speech may either way.
    openrouter_chat: AtomicBool,
    /// The services chat runs on with the server's own key for each.
    direct: RwLock<HashMap<DirectService, Arc<dyn LlmProvider>>>,
    /// The services the owner keeps chats off.
    direct_off: RwLock<HashSet<DirectService>>,
    /// Each person's ChatGPT sign-in; nobody's calls run on another's.
    chatgpt: RwLock<HashMap<Seat, ChatGptSlot>>,
    /// Each person's Grok sign-in, likewise.
    grok: RwLock<HashMap<Seat, GrokSlot>>,
    /// The context windows of the Grok models listed so far.
    grok_windows: RwLock<HashMap<String, u32>>,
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
        Self {
            access,
            openrouter: RwLock::new(openrouter),
            openrouter_chat: AtomicBool::new(true),
            direct: RwLock::default(),
            direct_off: RwLock::default(),
            chatgpt: RwLock::new(chatgpt),
            grok: RwLock::default(),
            grok_windows: RwLock::default(),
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

    /// Puts `seat`'s chats on their Grok plan at `url`, or takes them off it.
    pub fn set_grok(&self, seat: &Seat, tokens: Option<Arc<GrokTokens>>, url: &str) {
        let mut slots = crate::write(&self.grok);

        match tokens {
            Some(tokens) => {
                let provider =
                    ResponsesProvider::new(tokens.clone()).with_endpoint(url, grok::cli_headers());
                let provider = Arc::new(provider);
                slots.insert(seat.clone(), GrokSlot { tokens, provider })
            }
            None => slots.remove(seat),
        };
    }

    pub fn grok_tokens(&self, seat: &Seat) -> Option<Arc<GrokTokens>> {
        self.grok(seat).map(|slot| slot.tokens)
    }

    fn grok(&self, seat: &Seat) -> Option<GrokSlot> {
        crate::read(&self.grok).get(seat).cloned()
    }

    pub fn has_plan(&self, plan: Plan, seat: &Seat) -> bool {
        match plan {
            Plan::ChatGpt => self.has_chatgpt(seat),
            Plan::Grok => crate::read(&self.grok).contains_key(seat),
        }
    }

    pub fn has_any_plan(&self, seat: &Seat) -> bool {
        self.has_plan(Plan::ChatGpt, seat) || self.has_plan(Plan::Grok, seat)
    }

    pub fn set_direct(&self, service: DirectService, provider: Option<Arc<dyn LlmProvider>>) {
        let mut providers = crate::write(&self.direct);

        match provider {
            Some(provider) => providers.insert(service, provider),
            None => providers.remove(&service),
        };
    }

    /// Lets completions run on `service`, or keeps them off it.
    pub fn set_direct_chat(&self, service: DirectService, allowed: bool) {
        let mut off = crate::write(&self.direct_off);

        match allowed {
            true => off.remove(&service),
            false => off.insert(service),
        };
    }

    /// Whether the owner lets completions run on `service`, connected or not.
    pub fn direct_chat_allowed(&self, service: DirectService) -> bool {
        !crate::read(&self.direct_off).contains(&service)
    }

    /// Whether completions for `seat` can run on `service`: it has a key, is allowed, and
    /// is shared when the seat is a member's.
    pub fn chats_on_direct(&self, service: DirectService, seat: &Seat) -> bool {
        self.direct_for_chat(service, seat).is_some()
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
        self.openrouter()
            .filter(|_| self.shares_chat_with(seat) && self.openrouter_chat())
    }

    fn direct(&self, service: DirectService) -> Option<Arc<dyn LlmProvider>> {
        crate::read(&self.direct).get(&service).cloned()
    }

    fn direct_for_chat(&self, service: DirectService, seat: &Seat) -> Option<Arc<dyn LlmProvider>> {
        self.direct(service)
            .filter(|_| self.direct_chat_allowed(service) && self.shares_chat_with(seat))
    }

    /// Whether the server's chat providers are `seat`'s to use.
    fn shares_chat_with(&self, seat: &Seat) -> bool {
        *seat == Seat::Admin || self.access.is_shared(SharedUse::ChatModels)
    }

    fn chatgpt(&self, seat: &Seat) -> Option<ChatGptSlot> {
        crate::read(&self.chatgpt).get(seat).cloned()
    }

    /// Whose sign-in `request` runs on.
    fn seat_of(&self, request: &CompletionRequest) -> Option<Seat> {
        request.user.as_deref().map(|user| self.access.seat(user))
    }

    /// Lists a service's chat models with ids such as `zai:<model>`.
    async fn list_direct_models(
        &self,
        service: DirectService,
        provider: Arc<dyn LlmProvider>,
    ) -> Option<Vec<ModelInfo>> {
        let listing = timeout(DIRECT_MODELS_TIMEOUT, provider.list_models());
        let Some(mut models) = listing.await.ok().flatten() else {
            log::warn!("fetching {} models failed", service.name());
            return None;
        };
        models.retain(|info| service.chats(&info.id));

        for info in &mut models {
            service.correct(&info.id, &mut info.capabilities);
            let name = info.name.as_deref().unwrap_or(&info.id);
            info.name = Some(format!("{}: {name}", service.name()));
            info.id = service.model_id(&info.id);
        }

        Some(models)
    }

    fn complete_direct(
        &self,
        service: DirectService,
        seat: &Seat,
        mut request: CompletionRequest,
    ) -> CompletionStream {
        if let Some(provider) = self.direct_for_chat(service, seat) {
            // A service has no use for who asks.
            request.user = None;
            return provider.complete(request);
        }

        let why = if self.direct(service).is_none() {
            service.not_connected()
        } else if !self.direct_chat_allowed(service) {
            service.turned_off()
        } else {
            service.not_shared()
        };
        Box::pin(stream::once(async move { Err(anyhow!(why)) }))
    }

    /// Lists Grok plan models with ids such as `grok:<model>`, keeping their windows.
    async fn list_grok_models(&self, slot: &GrokSlot) -> Option<Vec<ModelInfo>> {
        let models = match timeout(PLAN_MODELS_TIMEOUT, slot.tokens.models()).await {
            Ok(Ok(models)) => models,
            Ok(Err(error)) => {
                log::warn!("fetching Grok models failed: {error:#}");
                return None;
            }
            Err(_) => {
                log::warn!("fetching Grok models timed out");
                return None;
            }
        };
        let listed = models.into_iter().map(|model| {
            let capabilities = grok_capabilities(&model.id);

            if let Some(window) = model.context_window {
                crate::write(&self.grok_windows).insert(model.id.clone(), window);
            }

            let name = model.name.as_deref().unwrap_or(&model.id);
            ModelInfo {
                name: Some(format!("Grok: {}", readable_model_name(name))),
                id: format!("{GROK_MODEL_PREFIX}{}", model.id),
                created_at: None,
                context_length: model.context_window,
                max_completion_tokens: None,
                categories: capabilities.categories(),
                capabilities,
                pricing: ModelPricing::default(),
                image: ImageModelCapabilities::default(),
                video: Default::default(),
            }
        });
        Some(listed.collect())
    }

    fn complete_grok(&self, seat: &Seat, mut request: CompletionRequest) -> CompletionStream {
        let Some(slot) = self.grok(seat) else {
            let why = Plan::Grok.not_connected();
            return Box::pin(stream::once(async move { Err(anyhow!(why)) }));
        };

        // The plan's models think from low to extra high.
        request.reasoning = match request.reasoning {
            ReasoningLevel::Minimal => ReasoningLevel::Low,
            ReasoningLevel::Max => ReasoningLevel::XHigh,
            level => level,
        };
        let events = slot.provider.complete(request);
        Box::pin(events.map(|event| event.map_err(grok_failure)))
    }

    /// Lists ChatGPT plan models with `openai:`-prefixed IDs and readable names.
    async fn list_chatgpt_models(&self, slot: &ChatGptSlot) -> Option<Vec<ModelInfo>> {
        let listing = timeout(PLAN_MODELS_TIMEOUT, slot.provider.list_models());
        let Some(mut models) = listing.await.ok().flatten() else {
            log::warn!("fetching ChatGPT models failed");
            return None;
        };

        for info in &mut models {
            let name = info.name.as_deref().map(str::trim);
            let name = name.filter(|name| !name.is_empty()).unwrap_or(&info.id);
            info.name = Some(format!("ChatGPT: {}", readable_model_name(name)));
            info.id = format!("{CHATGPT_MODEL_PREFIX}{}", info.id);
        }

        Some(models)
    }
}

/// What the Grok plan's model `name` can do; its list does not say.
fn grok_capabilities(name: &str) -> ModelCapabilities {
    ModelCapabilities {
        tool_calling: true,
        // In December 2026 grok-4.5 named the wrong colour of a plain picture each time.
        images: !name.starts_with("grok-4.5"),
        reasoning: true,
        ..Default::default()
    }
}

/// Says in the user's words that the plan refused a call; the rest stays as it was.
fn grok_failure(error: anyhow::Error) -> anyhow::Error {
    let said = format!("{error:#}");

    if said.contains("API error 403") {
        error.context(GROK_PLAN_REFUSED)
    } else if said.contains("API error 429") {
        error.context(GROK_LIMIT_REACHED)
    } else {
        error
    }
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
    ("xai", "xAI"),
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
        if let Some(service) = DirectService::of(&request.model) {
            return self
                .direct(service)
                .is_some_and(|provider| provider.supports_native_context(request));
        }

        if Plan::of(&request.model) == Some(Plan::Grok) {
            return self
                .seat_of(request)
                .and_then(|seat| self.grok(&seat))
                .is_some_and(|slot| slot.provider.supports_native_context(request));
        }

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
        if let Some(service) = DirectService::of(model) {
            return self.direct(service)?.context_window(model).await;
        }

        if Plan::of(model) == Some(Plan::Grok) {
            let known = crate::read(&self.grok_windows).get(model.name()).copied();

            if known.is_some() {
                return known;
            }

            // A plan may lack a model that another one has.
            let slots: Vec<_> = crate::read(&self.grok).values().cloned().collect();

            for slot in slots {
                self.list_grok_models(&slot).await;
                let window = crate::read(&self.grok_windows).get(model.name()).copied();

                if window.is_some() {
                    return window;
                }
            }

            return None;
        }

        match model.provider {
            Provider::OpenAi => {
                // A plan may lack a model that another one has.
                let slots: Vec<_> = crate::read(&self.chatgpt).values().cloned().collect();

                for slot in slots {
                    let window = slot.provider.context_window(model);

                    if let Ok(Some(window)) = timeout(PLAN_MODELS_TIMEOUT, window).await {
                        return Some(window);
                    }
                }

                None
            }
            _ => match self.openrouter() {
                Some(provider) => provider.context_window(model).await,
                None => None,
            },
        }
    }

    async fn capabilities(&self, model: &Model) -> ModelCapabilities {
        if let Some(service) = DirectService::of(model) {
            let Some(provider) = self.direct(service) else {
                return ModelCapabilities::default();
            };
            let mut capabilities = provider.capabilities(model).await;
            service.correct(model.name(), &mut capabilities);
            return capabilities;
        }

        if Plan::of(model) == Some(Plan::Grok) {
            return grok_capabilities(model.name());
        }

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
        let grok = self.grok(&seat);
        let direct = DirectService::ALL.into_iter().filter_map(|service| {
            let provider = self.direct_for_chat(service, &seat)?;
            Some(self.list_direct_models(service, provider))
        });

        let (chatgpt, grok, direct, openrouter) = tokio::join!(
            async {
                match chatgpt {
                    Some(slot) => self.list_chatgpt_models(&slot).await,
                    None => None,
                }
            },
            async {
                match grok {
                    Some(slot) => self.list_grok_models(&slot).await,
                    None => None,
                }
            },
            join_all(direct),
            async {
                match openrouter {
                    Some(provider) => provider.list_models().await,
                    None => None,
                }
            }
        );

        [chatgpt, grok]
            .into_iter()
            .chain(direct)
            .chain([openrouter])
            .flatten()
            .reduce(|mut all, more| {
                all.extend(more);
                all
            })
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        let Some(seat) = self.seat_of(&request) else {
            log::error!("model call with no user refused; model={}", request.model);
            return Box::pin(stream::once(async { Err(anyhow!(NO_CALLER)) }));
        };

        if let Some(service) = DirectService::of(&request.model) {
            return self.complete_direct(service, &seat, request);
        }

        if Plan::of(&request.model) == Some(Plan::Grok) {
            return self.complete_grok(&seat, request);
        }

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
                    let why = match self.has_any_plan(&seat) {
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
