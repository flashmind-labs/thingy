//! Per-user runtime memory backend settings and validation.

use super::Store;
use crate::{account::user::UserKey, protocol::MemoryBackendKind};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Row, types::Json};
use url::Url;

/// Provider key in `user_integrations` for a user's sealed Honcho API key.
pub(crate) const HONCHO_INTEGRATION_PROVIDER: &str = "honcho";

/// Default Honcho v3 API origin.
pub const DEFAULT_HONCHO_BASE_URL: &str = "https://api.honcho.dev";
/// Default prefix for per-user Honcho workspace ids.
pub const DEFAULT_HONCHO_WORKSPACE_PREFIX: &str = "thingy";
/// Default turn message sync behavior when Honcho is active.
pub const DEFAULT_HONCHO_SAVE_MESSAGES: bool = true;
/// Default per-request HTTP timeout for Honcho calls, in milliseconds.
pub const DEFAULT_HONCHO_TIMEOUT_MS: u32 = 5_000;
/// Shortest allowed Honcho HTTP timeout, in milliseconds.
pub const MIN_HONCHO_TIMEOUT_MS: u32 = 250;
/// Longest allowed Honcho HTTP timeout, in milliseconds.
pub const MAX_HONCHO_TIMEOUT_MS: u32 = 60_000;
/// Default maximum cosine distance threshold for Honcho conclusion queries.
pub const DEFAULT_HONCHO_MAX_COSINE_DISTANCE: f64 = 0.65;
/// Longest allowed workspace prefix so `<prefix>-<32 hex>` stays well inside Honcho's 512-byte id limit.
const MAX_WORKSPACE_PREFIX_LEN: usize = 64;
/// Maximum distinct `(base_url, workspace_id)` Honcho targets retained per account for cleanup.
const MAX_KNOWN_HONCHO_TARGETS: usize = 16;

/// One Honcho `(base_url, workspace_id)` pair an account has activated, retained so member
/// removal and chat deletion clean up earlier workspaces without sending a replaced credential
/// to a different origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HonchoTarget {
    pub base_url: String,
    pub workspace_id: String,
    #[serde(default)]
    pub key_id: String,
}

/// Stored per-user memory backend selection and Honcho parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryBackendRow {
    pub backend: MemoryBackendKind,
    pub honcho_base_url: String,
    pub honcho_workspace_prefix: String,
    pub honcho_save_messages: bool,
    pub honcho_timeout_ms: u32,
    pub honcho_max_cosine_distance: f64,
    pub honcho_targets: Vec<HonchoTarget>,
    /// Set once Hindsight was activated, so later deletions also reach the user's bank there.
    pub hindsight_used: bool,
}

impl Default for MemoryBackendRow {
    fn default() -> Self {
        Self {
            backend: MemoryBackendKind::Native,
            honcho_base_url: DEFAULT_HONCHO_BASE_URL.to_owned(),
            honcho_workspace_prefix: DEFAULT_HONCHO_WORKSPACE_PREFIX.to_owned(),
            honcho_save_messages: DEFAULT_HONCHO_SAVE_MESSAGES,
            honcho_timeout_ms: DEFAULT_HONCHO_TIMEOUT_MS,
            honcho_max_cosine_distance: DEFAULT_HONCHO_MAX_COSINE_DISTANCE,
            honcho_targets: Vec::new(),
            hindsight_used: false,
        }
    }
}

impl MemoryBackendRow {
    /// Records `(base_url, workspace_id, key_id)`, updating `key_id` if already present and
    /// bounding history to [`MAX_KNOWN_HONCHO_TARGETS`] most recent targets.
    pub fn record_target(&mut self, base_url: &str, workspace_id: &str, key_id: &str) {
        self.honcho_targets
            .retain(|t| !(t.base_url == base_url && t.workspace_id == workspace_id));
        if self.honcho_targets.len() >= MAX_KNOWN_HONCHO_TARGETS {
            let drop_count = self.honcho_targets.len() + 1 - MAX_KNOWN_HONCHO_TARGETS;
            self.honcho_targets.drain(0..drop_count);
        }
        self.honcho_targets.push(HonchoTarget {
            base_url: base_url.to_owned(),
            workspace_id: workspace_id.to_owned(),
            key_id: key_id.to_owned(),
        });
    }
}

/// Non-reversible 16-hex-char fingerprint of a Honcho API key so historical targets never send
/// a replaced API key to a different HTTP origin.
pub fn honcho_key_fingerprint(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Returns whether two Honcho base URLs share the exact same `(scheme, host, port)` origin.
pub fn same_honcho_origin(a: &str, b: &str) -> bool {
    let (Ok(ua), Ok(ub)) = (Url::parse(a), Url::parse(b)) else {
        return false;
    };
    ua.scheme().eq_ignore_ascii_case(ub.scheme())
        && match (ua.host_str(), ub.host_str()) {
            (Some(ha), Some(hb)) => ha.eq_ignore_ascii_case(hb),
            _ => false,
        }
        && ua.port_or_known_default() == ub.port_or_known_default()
}

/// Validates and normalizes a Honcho API origin URL (without trailing slash).
pub fn validate_honcho_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Honcho base URL cannot be empty");
    }

    let parsed = Url::parse(trimmed).map_err(|_| anyhow::anyhow!("invalid Honcho base URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("Honcho base URL must use http or https");
    }

    if parsed.host_str().is_none() {
        bail!("Honcho base URL must include a host");
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("Honcho base URL must not embed credentials");
    }

    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("Honcho base URL must not include a query string or fragment");
    }

    Ok(trimmed.trim_end_matches('/').to_owned())
}

/// Validates a Honcho workspace prefix against Honcho's `^[a-zA-Z0-9_-]+$` id rule.
pub fn validate_honcho_workspace_prefix(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_WORKSPACE_PREFIX_LEN {
        bail!("Honcho workspace prefix must be 1 to {MAX_WORKSPACE_PREFIX_LEN} characters");
    }

    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        bail!("Honcho workspace prefix may contain only ASCII letters, digits, '-' and '_'");
    }

    Ok(trimmed.to_owned())
}

/// Validates a Honcho per-request timeout in milliseconds.
pub fn validate_honcho_timeout_ms(timeout_ms: u32) -> Result<u32> {
    if !(MIN_HONCHO_TIMEOUT_MS..=MAX_HONCHO_TIMEOUT_MS).contains(&timeout_ms) {
        bail!(
            "Honcho timeout must be between {MIN_HONCHO_TIMEOUT_MS} and {MAX_HONCHO_TIMEOUT_MS} ms"
        );
    }

    Ok(timeout_ms)
}

/// Validates Honcho's maximum cosine distance threshold `(0.0, 1.0]`.
pub fn validate_honcho_max_cosine_distance(distance: f64) -> Result<f64> {
    if !distance.is_finite() || distance <= 0.0 || distance > 1.0 {
        bail!("Honcho max cosine distance must be greater than 0.0 and at most 1.0");
    }

    Ok(distance)
}

impl Store {
    /// Reads the user's saved memory backend row, or `None` before their first save.
    pub(crate) async fn memory_backend(&self, user: &UserKey) -> Result<Option<MemoryBackendRow>> {
        let row = sqlx::query(
            "SELECT backend, honcho_base_url, honcho_workspace_prefix, honcho_save_messages,
                    honcho_timeout_ms, honcho_max_cosine_distance, honcho_targets,
                    hindsight_used
             FROM user_memory_backends
             WHERE user_id = $1",
        )
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };

        let backend_raw: String = row.try_get(0)?;
        let backend = backend_raw
            .parse::<MemoryBackendKind>()
            .map_err(|_| anyhow::anyhow!("stored unknown memory backend {backend_raw:?}"))?;
        let timeout_raw: i32 = row.try_get(4)?;
        let honcho_timeout_ms = u32::try_from(timeout_raw)
            .map_err(|_| anyhow::anyhow!("stored negative honcho_timeout_ms {timeout_raw}"))?;
        let Json(honcho_targets): Json<Vec<HonchoTarget>> = row.try_get(6)?;

        Ok(Some(MemoryBackendRow {
            backend,
            honcho_base_url: row.try_get(1)?,
            honcho_workspace_prefix: row.try_get(2)?,
            honcho_save_messages: row.try_get(3)?,
            honcho_timeout_ms,
            honcho_max_cosine_distance: row.try_get(5)?,
            honcho_targets,
            hindsight_used: row.try_get(7)?,
        }))
    }

    /// Saves or updates the user's memory backend row.
    pub(crate) async fn save_memory_backend(
        &self,
        user: &UserKey,
        row: &MemoryBackendRow,
    ) -> Result<()> {
        if row.backend == MemoryBackendKind::Unknown {
            bail!("cannot save unknown memory backend");
        }

        let timeout_ms = i32::try_from(row.honcho_timeout_ms)
            .map_err(|_| anyhow::anyhow!("honcho_timeout_ms overflows INTEGER"))?;

        sqlx::query(
            "INSERT INTO user_memory_backends (
                 user_id, backend, honcho_base_url, honcho_workspace_prefix,
                 honcho_save_messages, honcho_timeout_ms, honcho_max_cosine_distance,
                 honcho_targets, hindsight_used, updated_at
             )
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW())
             ON CONFLICT (user_id) DO UPDATE SET
                 backend = EXCLUDED.backend,
                 honcho_base_url = EXCLUDED.honcho_base_url,
                 honcho_workspace_prefix = EXCLUDED.honcho_workspace_prefix,
                 honcho_save_messages = EXCLUDED.honcho_save_messages,
                 honcho_timeout_ms = EXCLUDED.honcho_timeout_ms,
                 honcho_max_cosine_distance = EXCLUDED.honcho_max_cosine_distance,
                 honcho_targets = EXCLUDED.honcho_targets,
                 hindsight_used = EXCLUDED.hindsight_used,
                 updated_at = NOW()",
        )
        .bind(user.as_ref())
        .bind(row.backend.as_ref())
        .bind(&row.honcho_base_url)
        .bind(&row.honcho_workspace_prefix)
        .bind(row.honcho_save_messages)
        .bind(timeout_ms)
        .bind(row.honcho_max_cosine_distance)
        .bind(Json(&row.honcho_targets))
        .bind(row.hindsight_used)
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}
