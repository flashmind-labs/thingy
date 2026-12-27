//! The browser sign-in: a client registered for each one, PKCE with no client
//! secret, and no refresh token kept.

use super::{CloudflareError, Endpoints};
use crate::agent::auth::Pkce;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::json;
use url::Url;

/// Where the desktop's loopback takes the code.
pub(crate) const CALLBACK_PATH: &str = "/cloudflare/callback";
const SCOPES: &str = "argotunnel.write dns.write zone.read";

#[derive(Deserialize)]
struct Registered {
    client_id: String,
}

/// Registers Thingy for one sign-in that comes back to `redirect_uri`, and gives its client id.
pub(crate) async fn register(
    http: &Client,
    endpoints: &Endpoints,
    redirect_uri: &str,
) -> Result<String, CloudflareError> {
    let response = http
        .post(&endpoints.register)
        .json(&json!({
            "client_name": "Thingy",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }))
        .send()
        .await
        .map_err(CloudflareError::Unreachable)?;

    if !response.status().is_success() {
        return Err(CloudflareError::Refused(format!(
            "the sign-in did not start ({}).",
            response.status()
        )));
    }

    let registered: Registered = response
        .json()
        .await
        .map_err(|_| CloudflareError::Unreadable)?;
    Ok(registered.client_id)
}

/// The page that asks the owner to allow Thingy.
pub(crate) fn authorize_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    pkce: &Pkce,
    state: &str,
) -> Result<Url, url::ParseError> {
    Url::parse_with_params(
        &endpoints.authorize,
        [
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("scope", SCOPES),
            ("state", state),
            ("code_challenge", &pkce.challenge),
            ("code_challenge_method", "S256"),
            ("resource", &endpoints.mcp),
        ],
    )
}

#[derive(Deserialize)]
struct Token {
    access_token: SecretString,
}

/// The access token for `code`.
pub(crate) async fn exchange(
    http: &Client,
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &SecretString,
) -> Result<SecretString, CloudflareError> {
    let response = http
        .post(&endpoints.token)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("code", code),
            ("code_verifier", verifier.expose_secret()),
            ("resource", &endpoints.mcp),
        ])
        .send()
        .await
        .map_err(CloudflareError::Unreachable)?;

    if !response.status().is_success() {
        return Err(CloudflareError::Refused(format!(
            "the sign-in did not finish ({}).",
            response.status()
        )));
    }

    let token: Token = response
        .json()
        .await
        .map_err(|_| CloudflareError::Unreadable)?;
    Ok(token.access_token)
}
