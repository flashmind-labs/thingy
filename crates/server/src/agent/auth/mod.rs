//! OAuth flows and credential storage for server-wide model providers:
//! ChatGPT plan usage (OpenAI Sign in with ChatGPT) and OpenRouter PKCE.

pub mod chatgpt;
pub mod loopback;
pub mod openrouter;

use crate::store::Seat;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::aead::Generate;
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a desktop OAuth attempt waits for its callback before expiring.
const PENDING_TTL: Duration = Duration::from_secs(10 * 60);

/// Maximum concurrent pending OAuth attempts kept in memory.
const MAX_PENDING: usize = 32;

/// PKCE S256 verifier and challenge pair.
#[derive(Clone)]
pub struct Pkce {
    pub verifier: SecretString,
    pub challenge: String,
}

impl Pkce {
    /// Generates a fresh 32-byte random verifier and its SHA-256 base64url challenge.
    pub fn generate() -> Self {
        let verifier = random_token::<32>();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose_secret().as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }
}

/// Cryptographically random URL-safe token (`N` random bytes, base64url no padding).
pub fn random_token<const N: usize>() -> SecretString {
    let bytes = <[u8; N]>::generate();
    SecretString::from(URL_SAFE_NO_PAD.encode(bytes))
}

/// Generates a random base64url string of 24 bytes (192 bits of entropy).
pub fn random_state() -> String {
    let bytes = <[u8; 24]>::generate();
    URL_SAFE_NO_PAD.encode(bytes)
}

/// In-memory pending OAuth flow created by `StartProviderAuth` and consumed by
/// `FinishProviderAuth`.
pub(crate) enum PendingFlow {
    ChatGpt {
        /// Who started it, and the only one who may finish it.
        seat: Seat,
        created_at: Instant,
        redirect_uri: String,
        verifier: SecretString,
        nonce: String,
        saved_client_id: Option<String>,
    },
    OpenRouter {
        created_at: Instant,
        verifier: SecretString,
    },
}

impl PendingFlow {
    fn created_at(&self) -> Instant {
        match self {
            Self::ChatGpt { created_at, .. } | Self::OpenRouter { created_at, .. } => *created_at,
        }
    }
}

/// Bounded map of pending desktop OAuth sessions, keyed by `state`.
#[derive(Default)]
pub(crate) struct PendingFlows {
    flows: Mutex<HashMap<String, PendingFlow>>,
}

impl PendingFlows {
    pub(crate) fn insert(&self, state: String, flow: PendingFlow) {
        let mut guard = crate::lock(&self.flows);
        let now = Instant::now();
        guard.retain(|_, pending| now.duration_since(pending.created_at()) < PENDING_TTL);

        if guard.len() >= MAX_PENDING
            && let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, pending)| pending.created_at())
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest);
        }

        guard.insert(state, flow);
    }

    pub(crate) fn take(&self, state: &str) -> Option<PendingFlow> {
        let mut guard = crate::lock(&self.flows);
        let now = Instant::now();
        guard.retain(|_, pending| now.duration_since(pending.created_at()) < PENDING_TTL);
        guard.remove(state)
    }
}

/// Validates that a redirect URI uses a loopback IPv4 address (`http://127.0.0.1:<port>/...`)
/// and matches `expected_path`.
pub fn validate_loopback_redirect(
    redirect_uri: &str,
    expected_path: &str,
) -> anyhow::Result<url::Url> {
    let parsed = url::Url::parse(redirect_uri)
        .map_err(|_| anyhow::anyhow!("redirect URI is not a valid URL"))?;

    anyhow::ensure!(
        parsed.scheme() == "http",
        "redirect URI must use http on 127.0.0.1"
    );
    anyhow::ensure!(
        parsed.host_str() == Some("127.0.0.1"),
        "redirect URI host must be 127.0.0.1"
    );
    anyhow::ensure!(
        parsed.port().is_some(),
        "redirect URI must include an explicit loopback port"
    );
    anyhow::ensure!(
        parsed.path() == expected_path,
        "redirect URI path must be {expected_path}"
    );
    anyhow::ensure!(
        parsed.query().is_none() && parsed.fragment().is_none(),
        "redirect URI must not have a query or fragment"
    );

    Ok(parsed)
}

/// Validates that a redirect URI uses `http` or `https` and matches
/// `expected_path`, with no query or fragment. Used for browser OAuth flows
/// such as OpenRouter where the web app may be served on a non-loopback host.
pub fn validate_web_redirect(redirect_uri: &str, expected_path: &str) -> anyhow::Result<url::Url> {
    let parsed = url::Url::parse(redirect_uri)
        .map_err(|_| anyhow::anyhow!("redirect URI is not a valid URL"))?;

    anyhow::ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "redirect URI must use http or https"
    );
    anyhow::ensure!(
        parsed.host_str().is_some(),
        "redirect URI must include a host"
    );
    anyhow::ensure!(
        parsed.path() == expected_path,
        "redirect URI path must be {expected_path}"
    );
    anyhow::ensure!(
        parsed.query().is_none() && parsed.fragment().is_none(),
        "redirect URI must not have a query or fragment"
    );

    Ok(parsed)
}

#[cfg(test)]
#[path = "../../tests/agent_auth.rs"]
mod tests;
