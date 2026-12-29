//! The caller's secrets for commands in Settings; values go in and never
//! come back.

use super::Reply;
use crate::{
    api::router::Cx,
    protocol::{
        AddSecret, ApiError, DeleteSecret, ForgetSecretAllow, ListSecretAllows, ListSecrets,
        Secret, SecretAllow, SecretText, UpdateSecret,
    },
    store::{self, SecretChange, SecretRow},
    vault::{HostPattern, SecretName},
};
use secrecy::{ExposeSecret, SecretString};
use std::time::SystemTime;

/// The shortest value taken: a shorter one would be hidden wherever its
/// characters happen to appear in a tool's output.
const MIN_VALUE: usize = 8;
/// The longest value taken.
const MAX_VALUE: usize = 16 * 1024;
/// The most hosts one secret may go to.
const MAX_HOSTS: usize = 32;

pub(super) async fn list_secrets(cx: Cx, _: ListSecrets) -> Reply<Vec<Secret>> {
    Ok(cx
        .user
        .secrets(&cx.app.credential_key)
        .await?
        .into_iter()
        .map(secret)
        .collect())
}

pub(super) async fn add_secret(
    cx: Cx,
    AddSecret { name, value, hosts }: AddSecret,
) -> Reply<Secret> {
    let name: SecretName = name
        .parse()
        .map_err(|e: crate::vault::NameError| ApiError::bad_request(e.to_string()))?;
    let hosts = hosts_of(&hosts)?;
    let value = value_of(&value)?;

    let added = cx
        .user
        .add_secret(&cx.app.credential_key, &name, &value, &hosts)
        .await?;
    cx.app.listeners.refresh();

    match added {
        Some(row) => Ok(secret(row)),
        None => Err(ApiError::bad_request(format!(
            "You already have a secret named {name}: change it instead."
        ))),
    }
}

pub(super) async fn update_secret(
    cx: Cx,
    UpdateSecret { name, hosts, value }: UpdateSecret,
) -> Reply<Secret> {
    let hosts = hosts.as_deref().map(hosts_of).transpose()?;
    let value = value.as_ref().map(value_of).transpose()?;
    let change = SecretChange {
        hosts: hosts.as_deref(),
        value: value.as_ref(),
    };

    let updated = cx
        .user
        .update_secret(&cx.app.credential_key, name.trim(), change)
        .await?;
    cx.app.listeners.refresh();

    match updated {
        Some(row) => Ok(secret(row)),
        None => Err(ApiError::NotFound {}),
    }
}

pub(super) async fn delete_secret(cx: Cx, DeleteSecret { name }: DeleteSecret) -> Reply<()> {
    let deleted = cx.user.delete_secret(name.trim()).await?;
    cx.app.listeners.refresh();

    match deleted {
        true => Ok(()),
        false => Err(ApiError::NotFound {}),
    }
}

pub(super) async fn list_secret_allows(cx: Cx, _: ListSecretAllows) -> Reply<Vec<SecretAllow>> {
    Ok(cx
        .user
        .secret_allows()
        .await?
        .into_iter()
        .map(allow)
        .collect())
}

pub(super) async fn forget_secret_allow(
    cx: Cx,
    ForgetSecretAllow { name, host }: ForgetSecretAllow,
) -> Reply<()> {
    match cx
        .user
        .forget_secret_allow(name.trim(), host.trim())
        .await?
    {
        true => Ok(()),
        false => Err(ApiError::NotFound {}),
    }
}

/// The hosts as patterns, each checked, without repeats.
fn hosts_of(hosts: &[String]) -> Reply<Vec<HostPattern>> {
    let mut patterns: Vec<HostPattern> = Vec::new();

    for host in hosts.iter().filter(|host| !host.trim().is_empty()) {
        let pattern: HostPattern = host
            .parse()
            .map_err(|e: crate::vault::NameError| ApiError::bad_request(e.to_string()))?;

        if !patterns.contains(&pattern) {
            patterns.push(pattern);
        }
    }

    if patterns.is_empty() {
        return Err(ApiError::bad_request(
            "Give at least one host the secret may go to, such as api.github.com.",
        ));
    }

    if patterns.len() > MAX_HOSTS {
        return Err(ApiError::bad_request(format!(
            "A secret may go to at most {MAX_HOSTS} hosts."
        )));
    }

    Ok(patterns)
}

/// The value, without the spaces around it.
fn value_of(value: &SecretText) -> Reply<SecretString> {
    let value = SecretString::from(value.expose().trim());

    if value.expose_secret().is_empty() {
        return Err(ApiError::bad_request("Paste the value first."));
    }

    if value.expose_secret().chars().count() < MIN_VALUE {
        return Err(ApiError::bad_request(format!(
            "A secret's value is at least {MIN_VALUE} characters."
        )));
    }

    if value.expose_secret().len() > MAX_VALUE {
        return Err(ApiError::bad_request("That value is too long."));
    }

    Ok(value)
}

fn secret(row: SecretRow) -> Secret {
    Secret {
        name: row.name,
        hosts: row.hosts,
        created_at: SystemTime::from(row.created_at),
        updated_at: SystemTime::from(row.updated_at),
        unreadable: row.unreadable,
        source: row.source,
    }
}

fn allow(allow: store::SecretAllow) -> SecretAllow {
    SecretAllow {
        name: allow.name,
        host: allow.host,
        created_at: SystemTime::from(allow.created_at),
    }
}

#[cfg(test)]
#[path = "../tests/api_secrets.rs"]
mod tests;
