//! Swapping placeholders for values in a request, and values back for
//! placeholders in its response.

use super::Entry;
use base64::{Engine, engine::general_purpose::STANDARD};
use hyper::{
    HeaderMap, Uri,
    header::{AUTHORIZATION, HeaderValue, PROXY_AUTHORIZATION},
    http::request::Parts,
};
use memchr::memmem;
use secrecy::ExposeSecret;
use std::{fmt, sync::Arc};

/// Where a request goes.
pub(super) struct Target<'a> {
    pub(super) host: &'a str,
    pub(super) https: bool,
}

/// Why the proxy will not send a request.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// It carries a secret to a host the secret is not allowed for.
    Host { secret: String, host: String },
    /// It carries a secret over plain HTTP.
    Plain { secret: String },
    /// A secret's value cannot go where its placeholder was.
    Unfit { secret: String },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host { secret, host } => write!(
                f,
                "Thingy's proxy refused this request: {secret} is not allowed for {host}. \
                 Only the user can allow it for more hosts, in Thingy's Settings > Secrets."
            ),
            Self::Plain { secret } => write!(
                f,
                "Thingy's proxy refused this request: {secret} only goes over HTTPS."
            ),
            Self::Unfit { secret } => write!(
                f,
                "Thingy's proxy refused this request: {secret}'s value cannot go in that \
                 header."
            ),
        }
    }
}

/// `bytes` with every `from` replaced by `to`; `None` when it has none.
pub(super) fn replace(bytes: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    let mut last = 0;
    let mut out = Vec::new();

    for at in memmem::find_iter(bytes, from) {
        out.extend_from_slice(&bytes[last..at]);
        out.extend_from_slice(to);
        last = at + from.len();
    }

    if last == 0 {
        return None;
    }

    out.extend_from_slice(&bytes[last..]);
    Some(out)
}

/// The credentials of a `Basic` authorization header, decoded.
fn basic(value: &HeaderValue) -> Option<Vec<u8>> {
    let text = value.to_str().ok()?;
    let (scheme, encoded) = text.trim().split_once(' ')?;

    match scheme.eq_ignore_ascii_case("basic") {
        true => STANDARD.decode(encoded.trim()).ok(),
        false => None,
    }
}

/// Whether `entry`'s placeholder is anywhere in the request.
fn carried(entry: &Entry, parts: &Parts, body: &[u8]) -> bool {
    let placeholder = entry.placeholder.as_ref().as_bytes();
    let has = |bytes: &[u8]| memmem::find(bytes, placeholder).is_some();

    has(parts.uri.to_string().as_bytes())
        || has(body)
        || parts
            .headers
            .values()
            .any(|value| has(value.as_bytes()) || basic(value).is_some_and(|decoded| has(&decoded)))
}

/// Swaps the placeholders of `entries` in the request for their values,
/// when it goes over HTTPS to a host each one's secret is allowed for.
/// Returns the entries it swapped.
pub(super) fn swap_request(
    parts: &mut Parts,
    body: &mut Vec<u8>,
    target: &Target<'_>,
    entries: &[Arc<Entry>],
) -> Result<Vec<Arc<Entry>>, Refusal> {
    let carried: Vec<Arc<Entry>> = entries
        .iter()
        .filter(|entry| carried(entry, parts, body))
        .cloned()
        .collect();

    for entry in &carried {
        let secret = entry.name.to_string();

        if !target.https {
            return Err(Refusal::Plain { secret });
        }

        if !entry.allows(target.host) {
            return Err(Refusal::Host {
                secret,
                host: target.host.to_owned(),
            });
        }
    }

    for entry in &carried {
        let from = entry.placeholder.as_ref().as_bytes();
        let to = entry.value.expose_secret().as_bytes();
        let unfit = || Refusal::Unfit {
            secret: entry.name.to_string(),
        };

        if let Some(uri) = replace(parts.uri.to_string().as_bytes(), from, to) {
            parts.uri = Uri::try_from(uri).map_err(|_| unfit())?;
        }

        for (name, value) in parts.headers.iter_mut() {
            if let Some(swapped) = replace(value.as_bytes(), from, to) {
                *value = HeaderValue::from_bytes(&swapped).map_err(|_| unfit())?;
            }

            let authorization = name == AUTHORIZATION || name == PROXY_AUTHORIZATION;

            if authorization
                && let Some(swapped) = basic(value).and_then(|decoded| replace(&decoded, from, to))
            {
                let encoded = format!("Basic {}", STANDARD.encode(swapped));
                *value = HeaderValue::try_from(encoded).map_err(|_| unfit())?;
            }
        }

        if let Some(swapped) = replace(body, from, to) {
            *body = swapped;
        }
    }

    Ok(carried)
}

/// `bytes` with the values of `entries` put back as their placeholders.
pub(super) fn scrub(bytes: &[u8], entries: &[Arc<Entry>]) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;

    for entry in entries {
        let current = out.as_deref().unwrap_or(bytes);
        let value = entry.value.expose_secret().as_bytes();

        if value.is_empty() {
            continue;
        }

        if let Some(scrubbed) = replace(current, value, entry.placeholder.as_ref().as_bytes()) {
            out = Some(scrubbed);
        }
    }

    out
}

/// `headers` with the values of `entries` put back as their placeholders.
pub(super) fn scrub_headers(headers: &mut HeaderMap, entries: &[Arc<Entry>]) {
    for value in headers.values_mut() {
        if let Some(scrubbed) = scrub(value.as_bytes(), entries)
            && let Ok(scrubbed) = HeaderValue::from_bytes(&scrubbed)
        {
            *value = scrubbed;
        }
    }
}
