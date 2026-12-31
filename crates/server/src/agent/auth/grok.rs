//! Signing in with a Grok subscription by device code, keeping the tokens, and the plan's
//! model list.
//!
//! We found no way to register a client of our own with xAI: like other assistants we
//! sign in as its Grok CLI, and the subscription's endpoint answers only requests that carry that CLI's
//! headers.

use super::{SharedRefresh, sealed_for};
use crate::{
    account::credentials::{CredentialKey, ServerAuthOwner},
    read,
    store::{Seat, Store},
    write,
};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use chrono::Utc;
use flashmind::llm::responses::AccessTokenSource;
use reqwest::{
    Client,
    header::{ACCEPT, HeaderMap, HeaderName, HeaderValue},
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};
use std::time::Duration;

const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const SCOPES: &str = "openid profile email offline_access grok-cli:access api:access";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const CLI_HEADERS: [(&str, &str); 5] = [
    ("x-xai-token-auth", "xai-grok-cli"),
    ("x-authenticateresponse", "authenticate-response"),
    ("x-grok-client-mode", "headless"),
    ("x-grok-client-version", "1.0.67"),
    ("x-grok-client-identifier", "grok-shell"),
];

const AUTH_PROVIDER_KEY: &str = "grok";
const REFRESH_MARGIN_SECS: i64 = 120;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Where signing in and the plan's models are, overridable in tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub device: String,
    pub token: String,
    pub revoke: String,
    pub userinfo: String,
    /// The base of the plan's Responses API.
    pub inference: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            device: "https://auth.x.ai/oauth2/device/code".to_owned(),
            token: "https://auth.x.ai/oauth2/token".to_owned(),
            revoke: "https://auth.x.ai/oauth2/revoke".to_owned(),
            userinfo: "https://auth.x.ai/oauth2/userinfo".to_owned(),
            inference: "https://cli-chat-proxy.grok.com/v1".to_owned(),
        }
    }
}

/// What the plan's endpoint asks of every request besides the token.
pub fn cli_headers() -> HeaderMap {
    CLI_HEADERS
        .into_iter()
        .map(|(name, value)| {
            (
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            )
        })
        .collect()
}

/// A sign-in waiting for the person to approve it on xAI's page.
pub struct DeviceCode {
    pub device_code: SecretString,
    pub user_code: String,
    /// The page to approve it on, with the code filled in.
    pub verification_url: String,
}

#[derive(Clone)]
pub struct StoredGrokAuth {
    pub refresh_token: SecretString,
    pub access_token: SecretString,
    pub expires_at: i64,
    pub email: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SealedGrokAuth {
    refresh_token: String,
    access_token: String,
    expires_at: i64,
    email: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    expires_in: i64,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
}

/// A model of the signed-in plan.
#[derive(Debug, Clone, Deserialize)]
pub struct PlanModel {
    pub id: String,
    pub name: Option<String>,
    pub context_window: Option<u32>,
}

/// Asks xAI for a code the person approves in a browser.
pub async fn request_device_code(client: &Client, endpoints: &Endpoints) -> Result<DeviceCode> {
    #[derive(Deserialize)]
    struct Response {
        device_code: String,
        user_code: String,
        verification_uri_complete: String,
    }

    let response: Response = client
        .post(&endpoints.device)
        .header(ACCEPT, "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", SCOPES)])
        .send()
        .await
        .context("asking xAI for a sign-in code")?
        .error_for_status()
        .context("xAI refused to start a sign-in")?
        .json()
        .await
        .context("reading xAI's sign-in code")?;

    Ok(DeviceCode {
        device_code: response.device_code.into(),
        user_code: response.user_code,
        verification_url: response.verification_uri_complete,
    })
}

/// Asks once whether the sign-in was approved; `None` while it still waits.
pub async fn poll_sign_in(
    client: &Client,
    endpoints: &Endpoints,
    device_code: &SecretString,
) -> Result<Option<StoredGrokAuth>> {
    let response = client
        .post(&endpoints.token)
        .header(ACCEPT, "application/json")
        .form(&[
            ("grant_type", DEVICE_GRANT),
            ("client_id", CLIENT_ID),
            ("device_code", device_code.expose_secret()),
        ])
        .send()
        .await
        .context("asking xAI whether the sign-in was approved")?;

    let status = response.status();

    if !status.is_success() {
        let refusal: OAuthError = response
            .json()
            .await
            .with_context(|| format!("xAI answered HTTP {status}"))?;

        match refusal.error.as_str() {
            "authorization_pending" | "slow_down" => return Ok(None),
            "access_denied" => bail!("the sign-in was declined"),
            "expired_token" => bail!("the sign-in code expired"),
            error => bail!("xAI answered {error}"),
        }
    }

    let tokens: TokenResponse = response.json().await.context("reading xAI's tokens")?;
    let refresh_token = tokens
        .refresh_token
        .context("xAI's tokens came without a refresh token")?;

    Ok(Some(StoredGrokAuth {
        email: account_email(client, endpoints, &tokens.access_token).await,
        refresh_token: refresh_token.into(),
        access_token: tokens.access_token.into(),
        expires_at: Utc::now().timestamp().saturating_add(tokens.expires_in),
    }))
}

/// Whose account signed in, only to show it; `None` when xAI does not say.
async fn account_email(client: &Client, endpoints: &Endpoints, token: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct UserInfo {
        email: Option<String>,
    }

    let response = client.get(&endpoints.userinfo).bearer_auth(token);
    let response = response.send().await.ok()?.error_for_status().ok()?;
    response.json::<UserInfo>().await.ok()?.email
}

/// Best-effort revocation of the refresh token on sign-out.
pub async fn revoke(
    client: &Client,
    endpoints: &Endpoints,
    refresh_token: &SecretString,
) -> Result<()> {
    client
        .post(&endpoints.revoke)
        .form(&[
            ("token", refresh_token.expose_secret()),
            ("token_type_hint", "refresh_token"),
            ("client_id", CLIENT_ID),
        ])
        .send()
        .await
        .context("revoking the Grok refresh token")?
        .error_for_status()
        .context("revoking the Grok refresh token")?;
    Ok(())
}

/// Seals `auth` and saves it for `seat`.
pub async fn save_auth(
    store: &Store,
    key: &CredentialKey,
    seat: &Seat,
    auth: &StoredGrokAuth,
    by: &str,
) -> Result<()> {
    let payload = SealedGrokAuth {
        refresh_token: auth.refresh_token.expose_secret().to_owned(),
        access_token: auth.access_token.expose_secret().to_owned(),
        expires_at: auth.expires_at,
        email: auth.email.clone(),
    };
    let json = serde_json::to_string(&payload).context("serializing the Grok sign-in")?;
    let sealed = key.seal_server_auth(
        &ServerAuthOwner {
            provider: &sealed_for(AUTH_PROVIDER_KEY, seat),
        },
        &SecretString::from(json),
    )?;
    store.set_grok_auth_sealed(seat, Some(&sealed), by).await
}

/// Loads and unseals the Grok sign-in stored for `seat`.
pub async fn load_auth(
    store: &Store,
    key: &CredentialKey,
    seat: &Seat,
) -> Result<Option<StoredGrokAuth>> {
    let Some(sealed) = store.grok_auth_sealed(seat).await? else {
        return Ok(None);
    };
    let plain = key.open_server_auth(
        &ServerAuthOwner {
            provider: &sealed_for(AUTH_PROVIDER_KEY, seat),
        },
        &sealed,
    )?;
    let parsed: SealedGrokAuth =
        serde_json::from_str(plain.expose_secret()).context("parsing the stored Grok sign-in")?;

    Ok(Some(StoredGrokAuth {
        refresh_token: parsed.refresh_token.into(),
        access_token: parsed.access_token.into(),
        expires_at: parsed.expires_at,
        email: parsed.email,
    }))
}

/// Refresh-serialized Grok bearer token source backed by Postgres.
pub struct GrokTokens {
    session: Arc<Session>,
    refreshing: SharedRefresh,
}

struct Session {
    auth: RwLock<StoredGrokAuth>,
    /// Whose sign-in it is, where refreshed tokens are saved.
    seat: Seat,
    store: Store,
    credential_key: Arc<CredentialKey>,
    client: Client,
    endpoints: Endpoints,
}

impl GrokTokens {
    pub fn new(
        seat: Seat,
        initial: StoredGrokAuth,
        store: Store,
        credential_key: Arc<CredentialKey>,
        endpoints: Endpoints,
    ) -> Self {
        let client = thingy_proto::https::client()
            .timeout(HTTP_TIMEOUT)
            .build()
            .unwrap_or_default();

        Self {
            session: Arc::new(Session {
                auth: RwLock::new(initial),
                seat,
                store,
                credential_key,
                client,
                endpoints,
            }),
            refreshing: SharedRefresh::default(),
        }
    }

    pub fn email(&self) -> Option<String> {
        read(&self.session.auth).email.clone()
    }

    /// The access token, unless it is about to expire.
    fn fresh_token(&self) -> Option<SecretString> {
        let auth = read(&self.session.auth);
        let until = Utc::now().timestamp().saturating_add(REFRESH_MARGIN_SECS);
        (auth.expires_at > until).then(|| auth.access_token.clone())
    }

    /// The refresh token to revoke on sign-out.
    pub async fn refresh_token(&self) -> SecretString {
        self.refreshing.settle().await;
        read(&self.session.auth).refresh_token.clone()
    }

    /// The models the signed-in plan lists.
    pub async fn models(&self) -> Result<Vec<PlanModel>> {
        #[derive(Deserialize)]
        struct Response {
            data: Vec<PlanModel>,
        }

        let token = self.access_token().await?;
        let response: Response = self
            .session
            .client
            .get(format!("{}/models", self.session.endpoints.inference))
            .headers(cli_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(response.data)
    }
}

#[async_trait]
impl AccessTokenSource for GrokTokens {
    async fn access_token(&self) -> Result<SecretString> {
        let refresh = || self.session.clone().refresh();
        self.refreshing.token(|| self.fresh_token(), refresh).await
    }
}

impl Session {
    /// Trades the refresh token for new tokens and keeps them.
    async fn refresh(self: Arc<Self>) -> Result<SecretString> {
        let mut auth = read(&self.auth).clone();
        let tokens = self.trade(&auth.refresh_token).await.map_err(|error| {
            anyhow!(
                "Grok sign-in expired or could not be refreshed. Reconnect Grok in Settings > Models. ({error:#})"
            )
        })?;

        auth.expires_at = Utc::now().timestamp().saturating_add(tokens.expires_in);
        auth.access_token = tokens.access_token.into();

        // xAI gives a new one each time.
        if let Some(refresh_token) = tokens.refresh_token {
            auth.refresh_token = refresh_token.into();
        }

        if let Err(error) = save_auth(
            &self.store,
            &self.credential_key,
            &self.seat,
            &auth,
            "server",
        )
        .await
        {
            log::warn!("saving refreshed Grok tokens failed: {error:#}");
        }

        let token = auth.access_token.clone();
        *write(&self.auth) = auth;
        Ok(token)
    }

    async fn trade(&self, refresh_token: &SecretString) -> Result<TokenResponse> {
        let response = self
            .client
            .post(&self.endpoints.token)
            .header(ACCEPT, "application/json")
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", CLIENT_ID),
                ("refresh_token", refresh_token.expose_secret()),
            ])
            .send()
            .await?
            .error_for_status()?;
        Ok(response.json().await?)
    }
}
