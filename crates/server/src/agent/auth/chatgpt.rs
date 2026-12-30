//! OpenAI Sign in with ChatGPT (SIWC) OAuth flow, JWKS ID-token verification,
//! serialized refresh-token rotation, and revocation.

use super::{Pkce, validate_loopback_redirect};
use crate::{
    account::credentials::{CredentialKey, ServerAuthOwner},
    lock, read,
    store::{Seat, Store},
    write,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use async_trait::async_trait;
use chrono::Utc;
use flashmind::llm::responses::AccessTokenSource;
use futures::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::task::AbortHandle;
use url::Url;

pub const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
pub const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
pub const JWKS_URL: &str = "https://auth.openai.com/.well-known/jwks.json";
pub const OIDC_DISCOVERY_URL: &str = "https://auth.openai.com/.well-known/openid-configuration";
pub const ISSUER: &str = "https://auth.openai.com";
pub const RESOURCE_URL: &str = "https://api.openai.com/v1";
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
pub const REQUIRED_SCOPE: &str = "chatgpt.tokens.use.direct";
pub const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
pub const DYNAMIC_CLIENT_ID: &str = "dynamic_agent_client";
pub const AGENT_NAME_HINT: &str = "Thingy";
pub const CALLBACK_PATH: &str = "/auth/callback";

const AUTH_PROVIDER_KEY: &str = "chatgpt";
const REFRESH_MARGIN_SECS: i64 = 120;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Endpoints used by the ChatGPT OAuth flow, overridable in tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub jwks: String,
    pub discovery: String,
    pub issuer: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            authorize: AUTHORIZE_URL.to_owned(),
            token: TOKEN_URL.to_owned(),
            jwks: JWKS_URL.to_owned(),
            discovery: OIDC_DISCOVERY_URL.to_owned(),
            issuer: ISSUER.to_owned(),
        }
    }
}

/// Persisted ChatGPT OAuth session, sealed at rest in `server_settings`.
#[derive(Clone)]
pub struct StoredChatGptAuth {
    pub client_id: String,
    pub refresh_token: SecretString,
    pub access_token: SecretString,
    pub id_token: SecretString,
    /// Unix epoch seconds when `access_token` expires.
    pub expires_at: i64,
    pub subject: String,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub account_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SealedChatGptAuth {
    client_id: String,
    refresh_token: String,
    access_token: String,
    id_token: String,
    expires_at: i64,
    subject: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    plan_type: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
}

impl std::fmt::Debug for StoredChatGptAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredChatGptAuth")
            .field("client_id", &self.client_id)
            .field("expires_at", &self.expires_at)
            .field("subject", &self.subject)
            .field("email", &self.email)
            .field("plan_type", &self.plan_type)
            .finish_non_exhaustive()
    }
}

/// Parameters for building the ChatGPT authorization URL.
pub struct AuthorizeParams<'a> {
    pub authorize_url: &'a str,
    pub redirect_uri: &'a str,
    pub host_id: &'a str,
    pub pkce: &'a Pkce,
    pub state: &'a str,
    pub nonce: &'a str,
    /// Previously issued `oaiapp_...` client ID when reauthorizing; `None` on first registration.
    pub saved_client_id: Option<&'a str>,
    pub id_token_hint: Option<&'a str>,
    pub login_hint: Option<&'a str>,
}

/// Builds the OpenAI SIWC authorize URL.
///
/// Never log the returned URL when `id_token_hint` is set.
pub fn build_authorize_url(params: &AuthorizeParams<'_>) -> Result<Url> {
    validate_loopback_redirect(params.redirect_uri, CALLBACK_PATH)?;

    let mut url = Url::parse(params.authorize_url).context("parsing ChatGPT authorize URL")?;
    {
        let mut query = url.query_pairs_mut();

        match params.saved_client_id {
            Some(client_id) if client_id != DYNAMIC_CLIENT_ID && !client_id.is_empty() => {
                query.append_pair("client_id", client_id);
            }
            _ => {
                query.append_pair("client_id", DYNAMIC_CLIENT_ID);
                query.append_pair("agent_name_hint", AGENT_NAME_HINT);
            }
        }

        query
            .append_pair("ext_agent_host_id", params.host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", params.redirect_uri)
            .append_pair("scope", SCOPES)
            .append_pair("resource", RESOURCE_URL)
            .append_pair("code_challenge", &params.pkce.challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", params.state)
            .append_pair("nonce", params.nonce);

        if let Some(hint) = params.id_token_hint.filter(|v| !v.is_empty()) {
            query.append_pair("id_token_hint", hint);
        }

        if let Some(hint) = params.login_hint.filter(|v| !v.is_empty()) {
            query.append_pair("login_hint", hint);
        }
    }

    Ok(url)
}

/// Parameters for exchanging a ChatGPT OAuth authorization code for tokens.
pub struct ExchangeParams<'a> {
    pub endpoints: &'a Endpoints,
    pub client_id: &'a str,
    pub code: &'a str,
    pub verifier: &'a SecretString,
    pub redirect_uri: &'a str,
    pub expected_nonce: &'a str,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

#[derive(Deserialize)]
struct IdTokenClaims {
    sub: String,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default, rename = "https://api.openai.com/auth")]
    auth: Option<OpenAiAuthClaim>,
}

#[derive(Deserialize)]
struct OpenAiAuthClaim {
    #[serde(default)]
    chatgpt_plan_type: Option<String>,
    #[serde(default)]
    chatgpt_account_id: Option<String>,
}

#[derive(Deserialize)]
struct OidcDiscovery {
    #[serde(default)]
    revocation_endpoint: Option<String>,
}

/// Exchanges the authorization code for tokens, validates scopes and verifies the
/// `id_token` RS256 signature against OpenAI's JWKS.
pub async fn exchange_code(
    client: &Client,
    params: &ExchangeParams<'_>,
) -> Result<StoredChatGptAuth> {
    ensure!(
        !params.client_id.trim().is_empty() && params.client_id != DYNAMIC_CLIENT_ID,
        "ChatGPT callback did not return an issued client_id"
    );
    ensure!(
        !params.code.trim().is_empty(),
        "authorization code is empty"
    );

    let mut form = HashMap::new();
    form.insert("grant_type", "authorization_code");
    form.insert("client_id", params.client_id);
    form.insert("code", params.code);
    form.insert("code_verifier", params.verifier.expose_secret());
    form.insert("redirect_uri", params.redirect_uri);
    form.insert("resource", RESOURCE_URL);

    let response = client
        .post(&params.endpoints.token)
        .form(&form)
        .send()
        .await
        .context("requesting ChatGPT tokens")?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if !status.is_success() {
        bail!(
            "ChatGPT token exchange failed ({status}): {}",
            summarize_oauth_error(&body)
        );
    }

    let tokens: TokenResponse =
        serde_json::from_str(&body).context("parsing ChatGPT token response")?;
    validate_token_response(&tokens)?;

    let refresh_token = tokens
        .refresh_token
        .filter(|t| !t.is_empty())
        .context("ChatGPT token response did not include a refresh_token")?;
    let id_token = tokens
        .id_token
        .filter(|t| !t.is_empty())
        .context("ChatGPT token response did not include an id_token")?;

    let claims = verify_id_token(
        client,
        &params.endpoints.jwks,
        &params.endpoints.issuer,
        &id_token,
        params.client_id,
        params.expected_nonce,
    )
    .await?;

    let expires_in = tokens.expires_in.unwrap_or(0);
    let expires_at = Utc::now().timestamp().saturating_add(expires_in);

    Ok(StoredChatGptAuth {
        client_id: params.client_id.to_owned(),
        refresh_token: SecretString::from(refresh_token),
        access_token: SecretString::from(tokens.access_token),
        id_token: SecretString::from(id_token),
        expires_at,
        subject: claims.sub,
        email: claims.email,
        plan_type: claims
            .auth
            .as_ref()
            .and_then(|a| a.chatgpt_plan_type.clone()),
        account_id: claims
            .auth
            .as_ref()
            .and_then(|a| a.chatgpt_account_id.clone()),
    })
}

fn validate_token_response(tokens: &TokenResponse) -> Result<()> {
    let token_type = tokens.token_type.as_deref().unwrap_or("");
    ensure!(
        token_type.eq_ignore_ascii_case("bearer"),
        "unexpected token_type {token_type:?}"
    );
    ensure!(
        tokens.expires_in.unwrap_or(0) > 0,
        "ChatGPT token response had non-positive expires_in"
    );

    let granted_scopes = tokens.scope.as_deref().unwrap_or("");
    ensure!(
        granted_scopes
            .split_whitespace()
            .any(|s| s == REQUIRED_SCOPE),
        "ChatGPT account did not grant {REQUIRED_SCOPE}"
    );

    ensure!(
        !tokens.access_token.is_empty(),
        "ChatGPT token response had an empty access_token"
    );
    Ok(())
}

async fn verify_id_token(
    client: &Client,
    jwks_url: &str,
    issuer: &str,
    id_token: &str,
    expected_client_id: &str,
    expected_nonce: &str,
) -> Result<IdTokenClaims> {
    let header = decode_header(id_token).context("decoding ChatGPT id_token header")?;
    ensure!(
        header.alg == Algorithm::RS256,
        "unexpected ChatGPT id_token algorithm {:?}",
        header.alg
    );

    let jwks: JwkSet = client
        .get(jwks_url)
        .send()
        .await
        .context("fetching ChatGPT JWKS")?
        .error_for_status()
        .context("ChatGPT JWKS endpoint returned an error")?
        .json()
        .await
        .context("parsing ChatGPT JWKS")?;

    let jwk = match header.kid.as_deref() {
        Some(kid) => jwks
            .find(kid)
            .with_context(|| format!("ChatGPT JWKS missing signing key {kid}"))?,
        None => jwks
            .keys
            .first()
            .context("ChatGPT JWKS returned no signing keys")?,
    };
    let decoding_key = DecodingKey::from_jwk(jwk).context("building RS256 key from JWKS")?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[expected_client_id]);
    validation.leeway = 60;

    let token = decode::<IdTokenClaims>(id_token, &decoding_key, &validation)
        .context("verifying ChatGPT id_token")?;
    ensure!(
        !token.claims.sub.trim().is_empty(),
        "ChatGPT id_token missing subject"
    );
    ensure!(
        token.claims.nonce.as_deref() == Some(expected_nonce),
        "ChatGPT id_token nonce mismatch"
    );

    Ok(token.claims)
}

/// Refreshes the ChatGPT access token using the stored rotating refresh token.
pub async fn refresh_tokens(
    client: &Client,
    token_url: &str,
    current: &StoredChatGptAuth,
) -> Result<StoredChatGptAuth> {
    let mut form = HashMap::new();
    form.insert("grant_type", "refresh_token");
    form.insert("client_id", current.client_id.as_str());
    form.insert("refresh_token", current.refresh_token.expose_secret());
    form.insert("resource", RESOURCE_URL);

    let response = client
        .post(token_url)
        .form(&form)
        .send()
        .await
        .context("refreshing ChatGPT tokens")?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if !status.is_success() {
        bail!(
            "ChatGPT token refresh failed ({status}): {}",
            summarize_oauth_error(&body)
        );
    }

    let tokens: TokenResponse =
        serde_json::from_str(&body).context("parsing ChatGPT refresh response")?;
    ensure!(
        !tokens.access_token.is_empty(),
        "ChatGPT refresh returned an empty access_token"
    );
    let expires_in = tokens.expires_in.unwrap_or(0);
    ensure!(
        expires_in > 0,
        "ChatGPT refresh returned non-positive expires_in"
    );

    let mut next = current.clone();
    next.access_token = SecretString::from(tokens.access_token);
    next.expires_at = Utc::now().timestamp().saturating_add(expires_in);

    if let Some(refresh_token) = tokens.refresh_token.filter(|t| !t.is_empty()) {
        next.refresh_token = SecretString::from(refresh_token);
    }

    if let Some(id_token) = tokens.id_token.filter(|t| !t.is_empty()) {
        next.id_token = SecretString::from(id_token);
    }

    Ok(next)
}

/// Best-effort revocation of a ChatGPT refresh token on disconnect.
pub async fn revoke_refresh_token(
    client: &Client,
    discovery_url: &str,
    client_id: &str,
    refresh_token: &SecretString,
) -> Result<()> {
    let discovery: OidcDiscovery = client
        .get(discovery_url)
        .send()
        .await
        .context("fetching OpenAI OIDC discovery document")?
        .error_for_status()
        .context("OpenAI OIDC discovery failed")?
        .json()
        .await
        .context("parsing OpenAI OIDC discovery")?;

    let Some(endpoint) = discovery.revocation_endpoint.filter(|v| !v.is_empty()) else {
        return Ok(());
    };

    let mut form = HashMap::new();
    form.insert("token", refresh_token.expose_secret());
    form.insert("token_type_hint", "refresh_token");
    form.insert("client_id", client_id);

    let response = client
        .post(&endpoint)
        .form(&form)
        .send()
        .await
        .context("revoking ChatGPT refresh token")?;

    if !response.status().is_success() {
        bail!("ChatGPT revocation returned HTTP {}", response.status());
    }

    Ok(())
}

/// Seals `auth` and saves it in Postgres `server_settings`.
pub async fn save_auth(
    store: &Store,
    key: &CredentialKey,
    seat: &Seat,
    auth: &StoredChatGptAuth,
    by: &str,
) -> Result<()> {
    let payload = SealedChatGptAuth {
        client_id: auth.client_id.clone(),
        refresh_token: auth.refresh_token.expose_secret().to_owned(),
        access_token: auth.access_token.expose_secret().to_owned(),
        id_token: auth.id_token.expose_secret().to_owned(),
        expires_at: auth.expires_at,
        subject: auth.subject.clone(),
        email: auth.email.clone(),
        plan_type: auth.plan_type.clone(),
        account_id: auth.account_id.clone(),
    };
    let json = serde_json::to_string(&payload).context("serializing ChatGPT auth")?;
    let sealed = key.seal_server_auth(
        &ServerAuthOwner {
            provider: &sealed_for(seat),
        },
        &SecretString::from(json),
    )?;
    store.set_chatgpt_auth_sealed(seat, Some(&sealed), by).await
}

/// What a sign-in is sealed for, so one saved for a person never opens for another.
fn sealed_for(seat: &Seat) -> Cow<'static, str> {
    match seat {
        Seat::Admin => AUTH_PROVIDER_KEY.into(),
        Seat::Member(user) => format!("{AUTH_PROVIDER_KEY}:{user}").into(),
    }
}

/// Loads and unseals the ChatGPT auth stored for `seat`.
pub async fn load_auth(
    store: &Store,
    key: &CredentialKey,
    seat: &Seat,
) -> Result<Option<StoredChatGptAuth>> {
    let Some(sealed) = store.chatgpt_auth_sealed(seat).await? else {
        return Ok(None);
    };
    let plain = key.open_server_auth(
        &ServerAuthOwner {
            provider: &sealed_for(seat),
        },
        &sealed,
    )?;
    let parsed: SealedChatGptAuth =
        serde_json::from_str(plain.expose_secret()).context("parsing stored ChatGPT auth")?;
    Ok(Some(StoredChatGptAuth {
        client_id: parsed.client_id,
        refresh_token: SecretString::from(parsed.refresh_token),
        access_token: SecretString::from(parsed.access_token),
        id_token: SecretString::from(parsed.id_token),
        expires_at: parsed.expires_at,
        subject: parsed.subject,
        email: parsed.email,
        plan_type: parsed.plan_type,
        account_id: parsed.account_id,
    }))
}

/// Removes the ChatGPT auth stored for `seat`.
pub async fn clear_auth(store: &Store, seat: &Seat, by: &str) -> Result<()> {
    store.set_chatgpt_auth_sealed(seat, None, by).await
}

/// Thread-safe, refresh-serialized ChatGPT bearer token source backed by Postgres.
pub struct ChatGptTokens {
    session: Arc<Session>,
    /// The refresh under way, which every caller shares: a refresh token works once.
    refreshing: Mutex<Option<Refresh>>,
}

#[derive(Clone)]
struct Refresh {
    /// Says whether it still runs, also when nobody waited for it.
    task: AbortHandle,
    token: Shared<BoxFuture<'static, Result<SecretString, String>>>,
}

impl Refresh {
    /// Starts one in a task of its own, so the new tokens are kept also when the caller is gone.
    fn start(session: Arc<Session>) -> Self {
        let refresh = tokio::spawn(session.refresh());
        let task = refresh.abort_handle();
        let token = async move {
            match refresh.await {
                Ok(token) => token.map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            }
        };

        Self {
            task,
            token: token.boxed().shared(),
        }
    }
}

struct Session {
    auth: RwLock<StoredChatGptAuth>,
    /// Whose sign-in it is, where refreshed tokens are saved.
    seat: Seat,
    store: Store,
    credential_key: Arc<CredentialKey>,
    client: Client,
    endpoints: Endpoints,
}

impl ChatGptTokens {
    pub fn new(
        seat: Seat,
        initial: StoredChatGptAuth,
        store: Store,
        credential_key: Arc<CredentialKey>,
    ) -> Self {
        Self::with_endpoints(seat, initial, store, credential_key, Endpoints::default())
    }

    pub fn with_endpoints(
        seat: Seat,
        initial: StoredChatGptAuth,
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
            refreshing: Mutex::default(),
        }
    }

    /// Snapshot of current account metadata (never exposes secrets).
    pub fn snapshot(&self) -> ChatGptAccount {
        let auth = read(&self.session.auth);
        ChatGptAccount {
            client_id: auth.client_id.clone(),
            email: auth.email.clone(),
            plan_type: auth.plan_type.clone(),
            subject: auth.subject.clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn expire(&self) {
        write(&self.session.auth).expires_at = 0;
    }

    /// The access token, unless it is about to expire.
    fn fresh_token(&self) -> Option<SecretString> {
        let auth = read(&self.session.auth);
        let until = Utc::now().timestamp().saturating_add(REFRESH_MARGIN_SECS);
        (auth.expires_at > until).then(|| auth.access_token.clone())
    }

    /// Snapshot needed to revoke the refresh token on sign-out. Waits for a refresh under way,
    /// which replaces that token.
    pub async fn revocation_material(&self) -> (String, SecretString) {
        let refreshing = lock(&self.refreshing).clone();

        if let Some(refreshing) = refreshing {
            // A failed one leaves the token as it was.
            let _ = refreshing.token.await;
        }

        let auth = read(&self.session.auth);
        (auth.client_id.clone(), auth.refresh_token.clone())
    }
}

/// Non-secret account metadata for a connected ChatGPT session.
#[derive(Debug, Clone)]
pub struct ChatGptAccount {
    pub client_id: String,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub subject: String,
}

#[async_trait]
impl AccessTokenSource for ChatGptTokens {
    async fn access_token(&self) -> Result<SecretString> {
        if let Some(token) = self.fresh_token() {
            return Ok(token);
        }

        let refreshing = {
            let mut refreshing = lock(&self.refreshing);

            match refreshing.as_ref().filter(|now| !now.task.is_finished()) {
                Some(now) => now.clone(),
                None => {
                    // One that ended since the check above may have refreshed it.
                    if let Some(token) = self.fresh_token() {
                        return Ok(token);
                    }

                    let refresh = Refresh::start(self.session.clone());
                    refreshing.insert(refresh).clone()
                }
            }
        };
        refreshing.token.await.map_err(anyhow::Error::msg)
    }
}

impl Session {
    /// Trades the refresh token for new tokens and keeps them.
    async fn refresh(self: Arc<Self>) -> Result<SecretString> {
        let old = read(&self.auth).clone();
        let refreshed = refresh_tokens(&self.client, &self.endpoints.token, &old)
            .await
            .map_err(|error| {
                anyhow!(
                    "ChatGPT sign-in expired or could not be refreshed. Reconnect ChatGPT in Settings > Models. ({error})"
                )
            })?;

        if let Err(error) = save_auth(
            &self.store,
            &self.credential_key,
            &self.seat,
            &refreshed,
            "server",
        )
        .await
        {
            log::warn!("saving refreshed ChatGPT tokens failed: {error:#}");
        }

        let token = refreshed.access_token.clone();
        *write(&self.auth) = refreshed;
        Ok(token)
    }
}

fn summarize_oauth_error(body: &str) -> String {
    #[derive(Deserialize)]
    struct OAuthError {
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        error_description: Option<String>,
    }

    if let Ok(parsed) = serde_json::from_str::<OAuthError>(body) {
        match (parsed.error, parsed.error_description) {
            (Some(code), Some(desc)) if !desc.is_empty() => return format!("{code}: {desc}"),
            (Some(code), _) => return code,
            (_, Some(desc)) if !desc.is_empty() => return desc,
            _ => {}
        }
    }

    let trimmed = body.trim();
    if trimmed.is_empty() {
        "empty error response".to_owned()
    } else {
        trimmed.chars().take(200).collect()
    }
}
