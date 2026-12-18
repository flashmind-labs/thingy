//! URL validation for custom MCP servers.

use reqwest::Url;

/// Why a URL is refused, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UrlError {
    #[error("The address must be a full http:// or https:// URL.")]
    NotHttp,
    #[error("The address must not carry a user name or password.")]
    Credentials,
}

/// The URL when it is http or https with a host and no credentials. Any host
/// is allowed, private and mesh addresses included, so a server on the
/// user's own network can be added.
pub(crate) async fn check_url(url: &str) -> Result<Url, UrlError> {
    let url = Url::parse(url.trim()).map_err(|_| UrlError::NotHttp)?;

    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(UrlError::NotHttp);
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(UrlError::Credentials);
    }

    Ok(url)
}

/// The host a call's limits are counted on.
pub(crate) fn host_of(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}
