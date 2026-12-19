//! What is left of the server's OpenRouter balance, for the app's header.
//! Read from OpenRouter at most once in `FRESH_FOR`, so every window asking
//! after each turn costs one request.

use super::App;
use crate::{AsyncMutex, protocol::Credits};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

/// How long a reading is kept before OpenRouter is asked again.
const FRESH_FOR: Duration = Duration::from_secs(20);

/// How long OpenRouter may take to answer, inside the app's wait for the reply.
const TIMEOUT: Duration = Duration::from_secs(10);

const OPENROUTER_API: &str = "https://openrouter.ai/api/v1";

/// The server's OpenRouter balance, read through its key.
pub(super) struct OpenRouterCredits {
    key: Option<SecretString>,
    /// Built on the first read, so a server or test that never reads needs no TLS set up.
    client: OnceLock<Client>,
    api: String,
    read: AsyncMutex<Option<Reading>>,
}

struct Reading {
    at: Instant,
    credits: Credits,
}

impl OpenRouterCredits {
    /// Reads the balance with `key`; with none every answer is unknown.
    pub(super) fn new(key: Option<SecretString>) -> Self {
        Self::at(key, OPENROUTER_API)
    }

    /// Asks the API at `api` instead of OpenRouter's, for tests.
    pub(super) fn at(key: Option<SecretString>, api: &str) -> Self {
        Self {
            key,
            client: OnceLock::new(),
            api: api.trim_end_matches('/').to_owned(),
            read: AsyncMutex::default(),
        }
    }

    /// The balance, from the last reading unless it is older than `FRESH_FOR`.
    /// A failed read keeps the last balance known, and waits as long to try again.
    pub(super) async fn get(&self) -> Credits {
        let Some(key) = &self.key else {
            return unknown();
        };
        let mut read = self.read.lock().await;

        if let Some(reading) = read.as_ref()
            && reading.at.elapsed() < FRESH_FOR
        {
            return reading.credits.clone();
        }

        let credits = match self.fetch(key).await {
            Some(credits) => credits,
            None => read
                .as_ref()
                .map_or_else(unknown, |reading| reading.credits.clone()),
        };
        *read = Some(Reading {
            at: Instant::now(),
            credits: credits.clone(),
        });
        credits
    }

    /// The account's credits, else what is left of the key's limit: an
    /// organization's key may not read the account.
    async fn fetch(&self, key: &SecretString) -> Option<Credits> {
        match self.ask::<AccountCredits>(key, "credits").await {
            Ok(account) => return Some(account.into()),
            Err(Refused::Forbidden) => {}
            Err(Refused::Other) => return None,
        }

        self.ask::<KeyInfo>(key, "key").await.ok().map(Into::into)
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

impl From<AccountCredits> for Credits {
    fn from(account: AccountCredits) -> Self {
        Self {
            remaining: Some(account.total_credits - account.total_usage),
            used: Some(account.total_usage),
            total: Some(account.total_credits),
        }
    }
}

/// `GET /key`: the key's own limit, null for a key without one.
#[derive(Deserialize)]
struct KeyInfo {
    limit: Option<f64>,
    limit_remaining: Option<f64>,
    usage: Option<f64>,
}

impl From<KeyInfo> for Credits {
    fn from(key: KeyInfo) -> Self {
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
}

#[cfg(test)]
#[path = "../tests/app_credits.rs"]
mod tests;
