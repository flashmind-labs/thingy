//! OpenRouter OAuth PKCE flow and sealed key storage.

use super::{Pkce, validate_loopback_redirect};
use crate::{
    account::credentials::{CredentialKey, ServerAuthOwner},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use url::Url;

pub const AUTHORIZE_URL: &str = "https://openrouter.ai/auth";
pub const EXCHANGE_URL: &str = "https://openrouter.ai/api/v1/auth/keys";
pub const KEY_LABEL: &str = "Thingy";
pub const CALLBACK_PATH: &str = "/auth/callback";

const AUTH_PROVIDER_KEY: &str = "openrouter";

/// Builds the OpenRouter OAuth PKCE authorization URL.
///
/// When `callback_url` is `None`, OpenRouter shows a single-use code on screen
/// for headless/SSH setup.
pub fn build_authorize_url(
    authorize_url: &str,
    callback_url: Option<&str>,
    pkce: &Pkce,
    state: Option<&str>,
) -> Result<Url> {
    if let Some(callback) = callback_url {
        validate_loopback_redirect(callback, CALLBACK_PATH)?;
    }

    let mut url = Url::parse(authorize_url).context("parsing OpenRouter authorize URL")?;
    {
        let mut query = url.query_pairs_mut();

        if let Some(callback) = callback_url {
            query.append_pair("callback_url", callback);
        }

        query
            .append_pair("code_challenge", &pkce.challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("key_label", KEY_LABEL);

        if let Some(state) = state.filter(|s| !s.is_empty()) {
            query.append_pair("state", state);
        }
    }

    Ok(url)
}

#[derive(Serialize)]
struct ExchangeRequest<'a> {
    code: &'a str,
    code_verifier: &'a str,
    code_challenge_method: &'static str,
}

#[derive(Deserialize)]
struct ExchangeResponse {
    key: String,
}

/// Exchanges an OpenRouter OAuth PKCE authorization code for an OpenRouter API key.
pub async fn exchange_code(
    client: &Client,
    exchange_url: &str,
    code: &str,
    verifier: &SecretString,
) -> Result<SecretString> {
    let code = code.trim();
    ensure!(!code.is_empty(), "OpenRouter authorization code is empty");

    let response = client
        .post(exchange_url)
        .json(&ExchangeRequest {
            code,
            code_verifier: verifier.expose_secret(),
            code_challenge_method: "S256",
        })
        .send()
        .await
        .context("exchanging OpenRouter authorization code")?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if !status.is_success() {
        let detail: String = body.trim().chars().take(200).collect();
        bail!("OpenRouter key exchange failed ({status}): {detail}");
    }

    let parsed: ExchangeResponse =
        serde_json::from_str(&body).context("parsing OpenRouter key exchange response")?;
    ensure!(
        !parsed.key.trim().is_empty(),
        "OpenRouter key exchange returned an empty key"
    );

    Ok(SecretString::from(parsed.key))
}

/// Seals `key` and saves it in Postgres `server_settings`.
pub async fn save_key(
    store: &Store,
    credential_key: &CredentialKey,
    api_key: &SecretString,
    by: &str,
) -> Result<()> {
    let sealed = credential_key.seal_server_auth(
        &ServerAuthOwner {
            provider: AUTH_PROVIDER_KEY,
        },
        api_key,
    )?;
    store.set_openrouter_key_sealed(Some(&sealed), by).await
}

/// Loads and unseals the stored OpenRouter OAuth API key from Postgres `server_settings`.
pub async fn load_key(
    store: &Store,
    credential_key: &CredentialKey,
) -> Result<Option<SecretString>> {
    let Some(sealed) = store.openrouter_key_sealed().await? else {
        return Ok(None);
    };
    let key = credential_key.open_server_auth(
        &ServerAuthOwner {
            provider: AUTH_PROVIDER_KEY,
        },
        &sealed,
    )?;
    Ok(Some(key))
}

/// Clears the stored OpenRouter OAuth API key from Postgres `server_settings`.
pub async fn clear_key(store: &Store, by: &str) -> Result<()> {
    store.set_openrouter_key_sealed(None, by).await
}
