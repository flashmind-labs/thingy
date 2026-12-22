//! What is left of the server's OpenRouter balance and what its key spent,
//! for the app's header. Read from OpenRouter at most once in `FRESH_FOR`, so
//! every window asking after each turn costs one read.

use super::App;
use crate::{
    AsyncMutex,
    account::user::User,
    protocol::{AccountSpend, Credits, UsageDetails},
};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    sync::{OnceLock, PoisonError, RwLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long a reading is kept before OpenRouter is asked again.
const FRESH_FOR: Duration = Duration::from_secs(20);

/// How long OpenRouter may take to answer, inside the app's wait for the reply.
const TIMEOUT: Duration = Duration::from_secs(10);

const OPENROUTER_API: &str = "https://openrouter.ai/api/v1";

/// The server's OpenRouter balance, read through its key.
pub(super) struct OpenRouterCredits {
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
pub(super) struct Known {
    pub(super) credits: Credits,
    pub(super) spend: AccountSpend,
}

impl OpenRouterCredits {
    /// Reads the balance with `key`; with none every answer is unknown.
    pub(super) fn new(key: Option<SecretString>) -> Self {
        Self::at(key, OPENROUTER_API)
    }

    /// Asks the API at `api` instead of OpenRouter's, for tests.
    pub(super) fn at(key: Option<SecretString>, api: &str) -> Self {
        Self {
            key: RwLock::new(key),
            client: OnceLock::new(),
            api: api.trim_end_matches('/').to_owned(),
            read: AsyncMutex::default(),
        }
    }

    /// Updates the OpenRouter API key live and drops any cached balance.
    pub(super) async fn set_key(&self, key: Option<SecretString>) {
        *self.key.write().unwrap_or_else(PoisonError::into_inner) = key;
        *self.read.lock().await = None;
    }

    /// The balance, from the last reading unless it is older than `FRESH_FOR`.
    pub(super) async fn get(&self) -> Credits {
        self.known().await.credits
    }

    /// The balance and the key's spending, from the last reading unless it is
    /// older than `FRESH_FOR`. A failed read keeps the last known, and waits
    /// as long to try again.
    pub(super) async fn known(&self) -> Known {
        let key = self
            .key
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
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
        }
    }
}

impl App {
    /// What is left of the server's OpenRouter balance.
    pub async fn credits(&self) -> Credits {
        self.credits.get().await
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
        let account = self.credits.known().await.spend;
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

#[cfg(test)]
#[path = "../tests/app_credits.rs"]
mod tests;
