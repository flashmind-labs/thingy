//! What is left of the server's OpenRouter balance and what its key spent,
//! for the app's header. Read from OpenRouter at most once in `FRESH_FOR`, so
//! every window asking after each turn costs one read.

use crate::app::App;
use crate::{
    AsyncMutex,
    account::user::User,
    agent::auth::chatgpt,
    protocol::{
        AccountSpend, ChatGptPlanSummary, Credits, ElevenLabsCredits, ServerServiceKey,
        UsageDetails,
    },
};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    sync::{OnceLock, RwLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long a reading is kept before OpenRouter is asked again.
const FRESH_FOR: Duration = Duration::from_secs(20);

/// How long OpenRouter may take to answer, inside the app's wait for the reply.
const TIMEOUT: Duration = Duration::from_secs(10);

const OPENROUTER_API: &str = "https://openrouter.ai/api/v1";
const ELEVENLABS_API: &str = "https://api.elevenlabs.io";
/// Where the desktop's Google AI usage link opens when a Google key is configured.
const GOOGLE_USAGE_URL: &str = "https://aistudio.google.com/spend";
/// How long an ElevenLabs subscription reading is kept before re-reading.
const ELEVENLABS_FRESH_FOR: Duration = Duration::from_secs(60);

/// The server's OpenRouter balance, read through its key.
pub(crate) struct OpenRouterCredits {
    key: RwLock<Option<SecretString>>,
    /// Built on the first read, so a server or test that never reads needs no TLS set up.
    client: OnceLock<Client>,
    api: String,
    read: AsyncMutex<Option<Reading>>,
}

struct Reading {
    at: Instant,
    known: Known,
}

/// What one read of OpenRouter told.
#[derive(Clone)]
pub(crate) struct Known {
    pub(crate) credits: Credits,
    pub(crate) spend: AccountSpend,
}

impl OpenRouterCredits {
    /// Reads the balance with `key`; with none every answer is unknown.
    pub(crate) fn new(key: Option<SecretString>) -> Self {
        Self::at(key, OPENROUTER_API)
    }

    /// Asks the API at `api` instead of OpenRouter's, for tests.
    pub(crate) fn at(key: Option<SecretString>, api: &str) -> Self {
        Self {
            key: RwLock::new(key),
            client: OnceLock::new(),
            api: api.trim_end_matches('/').to_owned(),
            read: AsyncMutex::default(),
        }
    }

    /// The server's OpenRouter key, if it has one.
    pub(crate) fn key(&self) -> Option<SecretString> {
        crate::read(&self.key).clone()
    }

    /// Updates the OpenRouter API key live and drops any cached balance.
    pub(crate) async fn set_key(&self, key: Option<SecretString>) {
        *crate::write(&self.key) = key;
        *self.read.lock().await = None;
    }

    /// The balance, from the last reading unless it is older than `FRESH_FOR`.
    pub(crate) async fn get(&self) -> Credits {
        self.known().await.credits
    }

    /// The balance and the key's spending, from the last reading unless it is
    /// older than `FRESH_FOR`. A failed read keeps the last known, and waits
    /// as long to try again.
    pub(crate) async fn known(&self) -> Known {
        let key = crate::read(&self.key).clone();
        let Some(key) = key else {
            return nothing();
        };
        let mut read = self.read.lock().await;

        if let Some(reading) = read.as_ref()
            && reading.at.elapsed() < FRESH_FOR
        {
            return reading.known.clone();
        }

        let known = match self.fetch(&key).await {
            Some(known) => known,
            None => read
                .as_ref()
                .map_or_else(nothing, |reading| reading.known.clone()),
        };
        *read = Some(Reading {
            at: Instant::now(),
            known: known.clone(),
        });
        known
    }

    /// The account's credits, else what is left of the key's limit: an
    /// organization's key may not read the account. The key says what it
    /// spent today, this week and this month.
    async fn fetch(&self, key: &SecretString) -> Option<Known> {
        let (account, key) = tokio::join!(
            self.ask::<AccountCredits>(key, "credits"),
            self.ask::<KeyInfo>(key, "key")
        );

        let credits = match (&account, &key) {
            (Ok(account), _) => account.into(),
            (Err(Refused::Forbidden), Ok(key)) => key.into(),
            (Err(_), _) => return None,
        };
        let key = key.ok();
        let spend = AccountSpend {
            today: key.as_ref().and_then(|key| key.usage_daily),
            week: key.as_ref().and_then(|key| key.usage_weekly),
            month: key.as_ref().and_then(|key| key.usage_monthly),
            total: match &account {
                Ok(account) => Some(account.total_usage),
                Err(_) => key.as_ref().and_then(|key| key.usage),
            },
        };
        Some(Known { credits, spend })
    }

    async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        key: &SecretString,
        path: &str,
    ) -> Result<T, Refused> {
        let client = self.client.get_or_init(|| {
            Client::builder()
                .timeout(TIMEOUT)
                .build()
                .unwrap_or_default()
        });
        let reply = client
            .get(format!("{}/{path}", self.api))
            .bearer_auth(key.expose_secret())
            .send()
            .await
            .map_err(|e| {
                log::info!("could not read OpenRouter's {path}: {e}");
                Refused::Other
            })?;

        match reply.status() {
            status if status.is_success() => {}
            StatusCode::FORBIDDEN => return Err(Refused::Forbidden),
            status => {
                log::info!("OpenRouter answered {path} with {status}");
                return Err(Refused::Other);
            }
        }

        let body = reply.bytes().await.map_err(|_| Refused::Other)?;
        let data: Data<T> = serde_json::from_slice(&body).map_err(|e| {
            log::info!("could not read OpenRouter's {path}: {e}");
            Refused::Other
        })?;
        Ok(data.data)
    }
}

/// Why OpenRouter gave no balance.
enum Refused {
    /// The key may not read it, so another place might say.
    Forbidden,
    Other,
}

fn unknown() -> Credits {
    Credits {
        remaining: None,
        used: None,
        total: None,
        elevenlabs: None,
        chatgpt: None,
        google_usage_url: None,
    }
}

fn nothing() -> Known {
    Known {
        credits: unknown(),
        spend: AccountSpend {
            today: None,
            week: None,
            month: None,
            total: None,
        },
    }
}

/// OpenRouter's replies, under `data`.
#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

/// `GET /credits`: what the account bought and used.
#[derive(Deserialize)]
struct AccountCredits {
    total_credits: f64,
    total_usage: f64,
}

impl From<&AccountCredits> for Credits {
    fn from(account: &AccountCredits) -> Self {
        Self {
            remaining: Some(account.total_credits - account.total_usage),
            used: Some(account.total_usage),
            total: Some(account.total_credits),
            elevenlabs: None,
            chatgpt: None,
            google_usage_url: None,
        }
    }
}

/// `GET /key`: the key's own limit, null for a key without one, and what it
/// spent in all, this UTC day, week (from Monday) and month.
#[derive(Deserialize)]
struct KeyInfo {
    limit: Option<f64>,
    limit_remaining: Option<f64>,
    usage: Option<f64>,
    #[serde(default)]
    usage_daily: Option<f64>,
    #[serde(default)]
    usage_weekly: Option<f64>,
    #[serde(default)]
    usage_monthly: Option<f64>,
}

impl From<&KeyInfo> for Credits {
    fn from(key: &KeyInfo) -> Self {
        Self {
            remaining: key.limit_remaining,
            used: key.usage,
            total: key.limit,
            elevenlabs: None,
            chatgpt: None,
            google_usage_url: None,
        }
    }
}

/// The server's ElevenLabs subscription character balance, read via `xi-api-key`.
pub(crate) struct ElevenLabsCreditsReader {
    key: RwLock<Option<SecretString>>,
    client: OnceLock<Client>,
    api: String,
    read: AsyncMutex<Option<ElevenLabsReading>>,
}

struct ElevenLabsReading {
    at: Instant,
    credits: Option<ElevenLabsCredits>,
}

#[derive(Deserialize)]
struct ElevenLabsSubscription {
    #[serde(default)]
    tier: Option<String>,
    character_count: u64,
    character_limit: u64,
    #[serde(default)]
    next_character_count_reset_unix: Option<i64>,
}

impl ElevenLabsCreditsReader {
    pub(crate) fn new(key: Option<SecretString>) -> Self {
        Self::at(key, ELEVENLABS_API)
    }

    pub(crate) fn at(key: Option<SecretString>, api: &str) -> Self {
        Self {
            key: RwLock::new(key),
            client: OnceLock::new(),
            api: api.trim_end_matches('/').to_owned(),
            read: AsyncMutex::default(),
        }
    }

    pub(crate) async fn set_key(&self, key: Option<SecretString>) {
        *crate::write(&self.key) = key;
        *self.read.lock().await = None;
    }

    pub(crate) async fn get(&self) -> Option<ElevenLabsCredits> {
        let key = crate::read(&self.key).clone()?;
        let mut read = self.read.lock().await;

        if let Some(reading) = read.as_ref()
            && reading.at.elapsed() < ELEVENLABS_FRESH_FOR
        {
            return reading.credits.clone();
        }

        let credits = match self.fetch(&key).await {
            ElevenLabsFetch::Known(credits) => Some(credits),
            ElevenLabsFetch::NotPermitted => None,
            ElevenLabsFetch::Failed => read.as_ref().and_then(|reading| reading.credits.clone()),
        };
        *read = Some(ElevenLabsReading {
            at: Instant::now(),
            credits: credits.clone(),
        });
        credits
    }

    async fn fetch(&self, key: &SecretString) -> ElevenLabsFetch {
        let client = self.client.get_or_init(|| {
            Client::builder()
                .timeout(TIMEOUT)
                .build()
                .unwrap_or_default()
        });
        let reply = match client
            .get(format!("{}/v1/user/subscription", self.api))
            .header("xi-api-key", key.expose_secret())
            .send()
            .await
        {
            Ok(reply) => reply,
            Err(error) => {
                log::info!("could not read ElevenLabs subscription: {error}");
                return ElevenLabsFetch::Failed;
            }
        };

        match reply.status() {
            status if status.is_success() => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                log::debug!("ElevenLabs key cannot read subscription balance");
                return ElevenLabsFetch::NotPermitted;
            }
            status => {
                log::info!("ElevenLabs subscription answered with {status}");
                return ElevenLabsFetch::Failed;
            }
        }

        let parsed: ElevenLabsSubscription = match reply.json().await {
            Ok(parsed) => parsed,
            Err(error) => {
                log::info!("could not parse ElevenLabs subscription: {error}");
                return ElevenLabsFetch::Failed;
            }
        };

        ElevenLabsFetch::Known(ElevenLabsCredits {
            used: parsed.character_count,
            limit: parsed.character_limit,
            resets_at: parsed
                .next_character_count_reset_unix
                .and_then(|secs| u64::try_from(secs).ok()),
            tier: parsed.tier,
        })
    }
}

enum ElevenLabsFetch {
    Known(ElevenLabsCredits),
    NotPermitted,
    Failed,
}

impl App {
    /// What is left of the server's OpenRouter balance, ElevenLabs character
    /// allowance, and connected ChatGPT plan summary.
    pub async fn credits(&self, user: &User) -> Credits {
        // The server's balances are its admin's to see.
        let mut credits = match user.is_member() {
            true => unknown(),
            false => {
                let (credits, elevenlabs) =
                    tokio::join!(self.credits.get(), self.elevenlabs_credits.get());
                Credits {
                    elevenlabs,
                    ..credits
                }
            }
        };

        if let Some(tokens) = self
            .provider_auth
            .as_ref()
            .and_then(|runtime| runtime.multi.chatgpt_tokens(&self.seat(user.id())))
        {
            let account = tokens.snapshot().await;
            let usage = self
                .store
                .chatgpt_usage_summary(user.id())
                .await
                .unwrap_or_default();
            credits.chatgpt = Some(ChatGptPlanSummary {
                connected: true,
                email: account.email,
                plan: account.plan_type,
                usage_url: chatgpt::USAGE_URL.to_owned(),
                tokens_today: usage.tokens_today,
                tokens_week: usage.tokens_week,
                calls_today: usage.calls_today,
                calls_week: usage.calls_week,
            });
        }

        if !user.is_member() && self.server_keys.key(ServerServiceKey::Google).is_some() {
            credits.google_usage_url = Some(GOOGLE_USAGE_URL.to_owned());
        }

        credits
    }

    /// What the server's OpenRouter key spent, and what `user`'s chat
    /// `session` cost when they own it.
    pub async fn usage_details(
        &self,
        user: &User,
        session: Option<Uuid>,
    ) -> anyhow::Result<UsageDetails> {
        let chat = match session {
            Some(chat) if user.owns_session(chat).await? => {
                Some(self.store.chat_usage(chat).await?)
            }
            _ => None,
        };
        let account = match user.is_member() {
            true => nothing().spend,
            false => self.credits.known().await.spend,
        };
        let served_last_day = self.store.served_last_day(user.id()).await?;

        Ok(match chat {
            Some(chat) => UsageDetails {
                account,
                chat: chat.turns,
                background: chat.background,
                last_reply: chat.last_turn,
                served_by: chat.served_by,
                background_served_by: chat.background_served_by,
                served_last_day,
            },
            None => UsageDetails {
                account,
                chat: None,
                background: None,
                last_reply: None,
                served_by: Vec::new(),
                background_served_by: Vec::new(),
                served_last_day,
            },
        })
    }
}
