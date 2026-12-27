//! The browser sign-in: PKCE with no client secret, and no refresh token.

use super::{CloudflareError, Endpoints};
use crate::agent::auth::Pkce;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use url::Url;

/// Where the desktop's loopback takes the code.
pub(crate) const CALLBACK_PATH: &str = "/cloudflare/callback";
const SCOPES: &str = "argotunnel.write dns.write zone.read";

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
