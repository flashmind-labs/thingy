//! 1Password Service Account integration: reads vaults and items via the
//! official `op` CLI using `OP_SERVICE_ACCOUNT_TOKEN` and maps them into
//! secrets for Thingy's secrets proxy.

use crate::{
    protocol::{OnePasswordSecretSummary, OnePasswordVault},
    store::{OpenedSecret, SecretRow},
    vault::{HostPattern, SecretName},
};
use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use thiserror::Error;
use tokio::{process::Command, time::timeout};
use url::Url;

/// Source label shown for secrets loaded from 1Password.
pub(crate) const SOURCE: &str = "1Password";

/// Where the server image keeps `op`.
const DEFAULT_BINARY: &str = "/usr/local/bin/op";
/// Environment variable overriding the `op` binary path (used by tests and custom setups).
const BIN_ENV: &str = "THINGY_OP_BIN";
/// Maximum time a single `op` command may take.
const CMD_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum concurrent `op item get` calls when loading a vault.
const MAX_CONCURRENT_GETS: usize = 4;
/// Minimum secret value length (matches `api/secrets.rs`).
const MIN_VALUE: usize = 8;
/// Maximum secret value length (matches `api/secrets.rs`).
const MAX_VALUE: usize = 16 * 1024;
/// Maximum hosts per secret (matches `api/secrets.rs`).
const MAX_HOSTS: usize = 32;

/// Why a 1Password call failed, worded for the user.
#[derive(Debug, Error)]
pub(crate) enum OnePasswordError {
    #[error("1Password CLI (op) is not installed on this server.")]
    Unavailable,
    #[error(
        "Paste a 1Password Service Account token (starts with ops_), not your account password or Secret Key."
    )]
    NotServiceAccountToken,
    #[error("1Password rejected that Service Account token. Check that it is valid and active.")]
    Unauthorized,
    #[error("This Service Account token has no vault access. Grant it read access to a vault.")]
    NoVaults,
    #[error("Could not reach 1Password. Try again in a moment.")]
    Unreachable(String),
    #[error("1Password returned data Thingy could not read.")]
    Unreadable(String),
}

/// Where the `op` binary lives on this machine.
#[derive(Clone, Debug)]
pub(crate) struct Install {
    pub(crate) binary: PathBuf,
}

impl Install {
    /// Finds `op` via `THINGY_OP_BIN`, `/usr/local/bin/op`, or `PATH`.
    pub(crate) fn find() -> Option<Self> {
        if let Ok(path) = env::var(BIN_ENV) {
            let path = PathBuf::from(path.trim());

            if path.is_file() {
                return Some(Self { binary: path });
            }
        }

        let default = Path::new(DEFAULT_BINARY);

        if default.is_file() {
            return Some(Self {
                binary: default.to_path_buf(),
            });
        }

        if let Some(paths) = env::var_os("PATH") {
            for dir in env::split_paths(&paths) {
                let candidate = dir.join("op");

                if candidate.is_file() {
                    return Some(Self { binary: candidate });
                }
            }
        }

        None
    }

    /// Lists vaults accessible to `token`.
    pub(crate) async fn vaults(
        &self,
        token: &SecretString,
    ) -> Result<Vec<OnePasswordVault>, OnePasswordError> {
        let raw = self.run(token, OpRead::VaultList).await?;
        let parsed: Vec<OpVault> = serde_json::from_slice(&raw)
            .map_err(|e| OnePasswordError::Unreadable(e.to_string()))?;

        Ok(parsed
            .into_iter()
            .map(|v| OnePasswordVault {
                id: v.id,
                name: v.name,
            })
            .collect())
    }

    /// Loads all vaults and eligible secrets accessible to `token`.
    pub(crate) async fn load(
        &self,
        token: &SecretString,
    ) -> Result<LoadedVaults, OnePasswordError> {
        if !token.expose_secret().starts_with("ops_") {
            return Err(OnePasswordError::NotServiceAccountToken);
        }

        let vaults = self.vaults(token).await?;

        if vaults.is_empty() {
            return Err(OnePasswordError::NoVaults);
        }

        let raw_items = self.run(token, OpRead::ItemList).await?;
        let summaries: Vec<OpItemSummary> = serde_json::from_slice(&raw_items)
            .map_err(|e| OnePasswordError::Unreadable(e.to_string()))?;

        let fetches = stream::iter(summaries)
            .map(|summary| {
                let binary = self.clone();
                let token = token.clone();
                async move {
                    let read = OpRead::ItemGet {
                        id: summary.id.as_str(),
                        vault_id: summary.vault.id.as_str(),
                    };
                    match binary.run(&token, read).await {
                        Ok(bytes) => match serde_json::from_slice::<OpItemDetail>(&bytes) {
                            Ok(detail) => Some(detail),
                            Err(error) => {
                                log::warn!(
                                    "onepassword: skipping unreadable item {}: {error}",
                                    summary.id
                                );
                                None
                            }
                        },
                        Err(error) => {
                            log::warn!("onepassword: failed to read item {}: {error}", summary.id);
                            None
                        }
                    }
                }
            })
            .buffer_unordered(MAX_CONCURRENT_GETS)
            .collect::<Vec<_>>()
            .await;

        let mut seen_names = HashSet::new();
        let mut secrets = Vec::new();
        let mut skipped_no_hosts = 0usize;

        for detail in fetches.into_iter().flatten() {
            let Some(name) = secret_name_from_title(&detail.title) else {
                continue;
            };
            let hosts = extract_hosts(&detail);

            if hosts.is_empty() {
                skipped_no_hosts += 1;
                continue;
            }

            let Some(mapped) = map_item(name, hosts, detail) else {
                continue;
            };

            if seen_names.insert(mapped.opened.name.clone()) {
                secrets.push(mapped);
            }
        }

        secrets.sort_by(|a, b| a.row.name.cmp(&b.row.name));
        let warnings = permission_warnings(&vaults, skipped_no_hosts);

        Ok(LoadedVaults {
            vaults,
            secrets,
            warnings,
        })
    }

    async fn run(&self, token: &SecretString, op: OpRead<'_>) -> Result<Vec<u8>, OnePasswordError> {
        let mut cmd = Command::new(&self.binary);
        cmd.env_clear()
            .env("OP_SERVICE_ACCOUNT_TOKEN", token.expose_secret())
            .env("OP_BIOMETRIC_UNLOCK_ENABLED", "false")
            .env("HOME", "/tmp")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        for keep in ["PATH", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
            if let Ok(val) = env::var(keep) {
                cmd.env(keep, val);
            }
        }

        match op {
            OpRead::VaultList => {
                cmd.args(["vault", "list", "--format=json"]);
            }
            OpRead::ItemList => {
                cmd.args(["item", "list", "--format=json"]);
            }
            OpRead::ItemGet { id, vault_id } => {
                cmd.args([
                    "item",
                    "get",
                    id,
                    "--vault",
                    vault_id,
                    "--reveal",
                    "--format=json",
                ]);
            }
        }

        let output = timeout(CMD_TIMEOUT, cmd.output())
            .await
            .map_err(|_| OnePasswordError::Unreachable("1Password timed out".to_owned()))?
            .map_err(|e| OnePasswordError::Unreachable(e.to_string()))?;

        if output.status.success() {
            return Ok(output.stdout);
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let lower = stderr.to_ascii_lowercase();

        if lower.contains("invalid")
            || lower.contains("unauthorized")
            || lower.contains("authentication")
            || lower.contains("401")
            || lower.contains("403")
            || lower.contains("service account")
        {
            return Err(OnePasswordError::Unauthorized);
        }

        Err(OnePasswordError::Unreachable(stderr))
    }
}

/// The only `op` operations Thingy may execute: strictly read-only.
enum OpRead<'a> {
    VaultList,
    ItemList,
    ItemGet { id: &'a str, vault_id: &'a str },
}

/// A 1Password item mapped into both its display row and opened proxy secret.
pub(crate) struct OnePasswordSecret {
    pub(crate) row: SecretRow,
    pub(crate) opened: OpenedSecret,
}

/// Snapshot of a user's 1Password vaults and mapped secrets.
pub(crate) struct LoadedVaults {
    pub(crate) vaults: Vec<OnePasswordVault>,
    pub(crate) secrets: Vec<OnePasswordSecret>,
    pub(crate) warnings: Vec<String>,
}

impl LoadedVaults {
    pub(crate) fn summaries(&self) -> Vec<OnePasswordSecretSummary> {
        self.secrets
            .iter()
            .map(|s| OnePasswordSecretSummary {
                name: s.row.name.clone(),
                hosts: s.row.hosts.clone(),
            })
            .collect()
    }
}

fn permission_warnings(vaults: &[OnePasswordVault], skipped_no_hosts: usize) -> Vec<String> {
    let mut warnings = Vec::new();

    if vaults.len() > 1 {
        warnings.push(format!(
            "This token can read {} vaults. Scope it to one dedicated vault for Thingy.",
            vaults.len()
        ));
    }

    for vault in vaults {
        if matches!(
            vault.name.trim().to_ascii_lowercase().as_str(),
            "personal" | "private" | "employee"
        ) {
            warnings.push(format!(
                "This token can read your \"{}\" vault. Use a dedicated vault instead.",
                vault.name
            ));
        }
    }

    if skipped_no_hosts > 0 {
        let noun = if skipped_no_hosts == 1 {
            "item"
        } else {
            "items"
        };
        warnings.push(format!(
            "Skipped {skipped_no_hosts} {noun} with no website URL or hosts field."
        ));
    }

    warnings
}

#[derive(Deserialize)]
struct OpVault {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct OpItemSummary {
    id: String,
    vault: OpVaultRef,
}

#[derive(Deserialize)]
struct OpVaultRef {
    id: String,
}

#[derive(Deserialize)]
struct OpItemDetail {
    title: String,
    #[serde(default)]
    urls: Vec<OpUrl>,
    #[serde(default)]
    fields: Vec<OpField>,
    #[serde(default)]
    created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    updated_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct OpUrl {
    #[serde(default)]
    href: String,
}

#[derive(Deserialize)]
struct OpField {
    #[serde(default)]
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    value: Option<String>,
}

/// Converts a 1Password item title into a valid Thingy `SecretName`.
pub(crate) fn secret_name_from_title(title: &str) -> Option<SecretName> {
    let mut normalized = String::with_capacity(title.len());
    let mut prev_underscore = false;

    for ch in title.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch.to_ascii_uppercase());
            prev_underscore = false;
        } else if !prev_underscore && !normalized.is_empty() {
            normalized.push('_');
            prev_underscore = true;
        }
    }

    let normalized = normalized.trim_matches('_');

    if normalized.is_empty() {
        return None;
    }

    let prefixed = if normalized
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        format!("_{normalized}")
    } else {
        normalized.to_owned()
    };

    let truncated: String = prefixed.chars().take(64).collect();
    truncated.parse::<SecretName>().ok()
}

/// Extracts allowed `HostPattern`s from an item's `urls` and any `hosts` / `allowed_hosts` / `hostname` field.
fn extract_hosts(detail: &OpItemDetail) -> Vec<HostPattern> {
    let mut patterns = Vec::new();
    let mut push_host = |raw: &str| {
        let trimmed = raw.trim();

        if trimmed.is_empty() || patterns.len() >= MAX_HOSTS {
            return;
        }

        let candidate = if trimmed.contains("://") {
            Url::parse(trimmed)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
        } else if trimmed.starts_with("*.") {
            Some(trimmed.to_owned())
        } else if trimmed.contains('/') || trimmed.contains(':') {
            Url::parse(&format!("https://{trimmed}"))
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
        } else {
            Some(trimmed.to_owned())
        };

        if let Some(host) = candidate
            && let Ok(pattern) = host.parse::<HostPattern>()
            && !patterns.contains(&pattern)
        {
            patterns.push(pattern);
        }
    };

    for url in &detail.urls {
        push_host(&url.href);
    }

    for field in &detail.fields {
        let label = field.label.trim().to_ascii_lowercase();
        let id = field.id.trim().to_ascii_lowercase();

        let is_hosts_field = matches!(
            label.as_str(),
            "hosts" | "allowed_hosts" | "allowed hosts" | "host" | "hostname"
        ) || matches!(id.as_str(), "hosts" | "allowed_hosts" | "hostname");

        if is_hosts_field && let Some(value) = field.value.as_deref() {
            for part in value.split(|c: char| c == ',' || c.is_whitespace()) {
                push_host(part);
            }
        }
    }

    patterns
}

/// Picks the primary secret value from an item's fields.
fn extract_value(fields: &[OpField]) -> Option<SecretString> {
    let pick = |predicate: &dyn Fn(&OpField) -> bool| -> Option<SecretString> {
        fields.iter().find(|f| predicate(f)).and_then(|f| {
            let trimmed = f.value.as_deref()?.trim();
            let count = trimmed.chars().count();

            if count >= MIN_VALUE && trimmed.len() <= MAX_VALUE {
                Some(SecretString::from(trimmed.to_owned()))
            } else {
                None
            }
        })
    };

    pick(&|f| f.purpose.eq_ignore_ascii_case("PASSWORD"))
        .or_else(|| pick(&|f| f.kind.eq_ignore_ascii_case("CONCEALED")))
        .or_else(|| {
            pick(&|f| {
                let id = f.id.trim().to_ascii_lowercase();
                let label = f.label.trim().to_ascii_lowercase();
                matches!(
                    id.as_str(),
                    "credential" | "password" | "token" | "api_key" | "secret" | "key"
                ) || matches!(
                    label.as_str(),
                    "credential" | "password" | "token" | "api key" | "api_key" | "secret" | "key"
                )
            })
        })
}

fn map_item(
    name: SecretName,
    hosts: Vec<HostPattern>,
    detail: OpItemDetail,
) -> Option<OnePasswordSecret> {
    let value = extract_value(&detail.fields)?;
    let now = Utc::now();
    let created_at = detail.created_at.unwrap_or(now);
    let updated_at = detail.updated_at.unwrap_or(created_at);

    let row = SecretRow {
        name: name.to_string(),
        hosts: hosts.iter().map(ToString::to_string).collect(),
        created_at,
        updated_at,
        unreadable: false,
        source: Some(SOURCE.to_owned()),
    };
    let opened = OpenedSecret { name, hosts, value };

    Some(OnePasswordSecret { row, opened })
}
