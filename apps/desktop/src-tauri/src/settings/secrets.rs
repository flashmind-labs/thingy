//! Secrets for the assistant's commands: listing them by name with the
//! hosts the user allowed them on for good, adding one, changing its hosts
//! or value, deleting it, and taking back an Always. A value passes through
//! once, on its way to the server; nothing here keeps or logs it.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use serde::Serialize;
use thingy_desktop_core::thingy::epoch_ms;
use thingy_proto::{
    AddSecret, ApiError, DeleteSecret, ForgetSecretAllow, ListSecretAllows, ListSecrets, Secret,
    SecretAllow, SecretText, UpdateSecret,
};

/// A secret as Settings lists it, without a value. Times are in
/// milliseconds since the Unix epoch.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SecretView {
    pub name: String,
    pub hosts: Vec<String>,
    pub created_at: u64,
    pub updated_at: u64,
    /// The server can no longer open it; the user has to enter it again.
    pub unreadable: bool,
    /// Its hosts the user allowed it on with Always, where commands in any
    /// chat, routine or agent use it without asking.
    pub always: Vec<String>,
}

impl From<Secret> for SecretView {
    fn from(secret: Secret) -> Self {
        Self {
            name: secret.name,
            hosts: secret.hosts,
            created_at: epoch_ms(secret.created_at),
            updated_at: epoch_ms(secret.updated_at),
            unreadable: secret.unreadable,
            always: Vec::new(),
        }
    }
}

/// The user's secrets by name, each with its Always hosts; `None` from a
/// server too old to keep them. A server that keeps secrets but no allows
/// lists none.
#[tauri::command]
pub async fn list_secrets(thingy: Service<'_>) -> Result<Option<Vec<SecretView>>> {
    let secrets = match thingy.call(ListSecrets {}).await {
        Ok(secrets) => secrets,
        Err(e) if unknown_op(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    let allows = match thingy.call(ListSecretAllows {}).await {
        Ok(allows) => allows,
        Err(e) if unknown_op(&e) => Vec::new(),
        Err(e) => return Err(e),
    };

    Ok(Some(with_allows(secrets, allows)))
}

/// Takes back the Always of secret `name` on `host`, so its next use there
/// asks again. One already gone counts as taken back.
#[tauri::command]
pub async fn forget_secret_allow(thingy: Service<'_>, name: String, host: String) -> Result<()> {
    match thingy.call(ForgetSecretAllow { name, host }).await {
        Err(DesktopError::Api(ApiError::NotFound {})) => Ok(()),
        answer => plain(answer),
    }
}

/// Each secret with the hosts `allows` lists for it.
fn with_allows(secrets: Vec<Secret>, allows: Vec<SecretAllow>) -> Vec<SecretView> {
    secrets
        .into_iter()
        .map(|secret| {
            let mut view = SecretView::from(secret);
            view.always = allows
                .iter()
                .filter(|allow| allow.name == view.name)
                .map(|allow| allow.host.clone())
                .collect();
            view
        })
        .collect()
}

/// Saves secret `name` for commands that reach `hosts`. A refused name or
/// host says why in plain words.
#[tauri::command]
pub async fn add_secret(
    thingy: Service<'_>,
    name: String,
    value: SecretText,
    hosts: Vec<String>,
) -> Result<SecretView> {
    let Some(value) = tidy_value(value) else {
        return Err(DesktopError::BadRequest("Enter the secret's value.".into()));
    };
    let request = AddSecret {
        name: name.trim().to_owned(),
        value,
        hosts,
    };

    plain(thingy.call(request).await).map(SecretView::from)
}

/// Changes secret `name`'s hosts, replaces its value, or both; `None`, or
/// an empty value, keeps that part.
#[tauri::command]
pub async fn update_secret(
    thingy: Service<'_>,
    name: String,
    hosts: Option<Vec<String>>,
    value: Option<SecretText>,
) -> Result<SecretView> {
    let request = UpdateSecret {
        name,
        hosts,
        value: value.and_then(tidy_value),
    };

    plain(thingy.call(request).await).map(SecretView::from)
}

#[tauri::command]
pub async fn delete_secret(thingy: Service<'_>, name: String) -> Result<()> {
    plain(thingy.call(DeleteSecret { name }).await)
}

/// `value` trimmed, or `None` when nothing is left.
fn tidy_value(value: SecretText) -> Option<SecretText> {
    match value.expose().trim() {
        "" => None,
        text => Some(SecretText::new(text)),
    }
}

/// A refusal as the server worded it, and a secret gone since it was listed
/// in words the page can show.
fn plain<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "That secret is gone. It may have been deleted elsewhere.".into(),
        )),
        answer => answer,
    }
}

#[cfg(test)]
#[path = "../tests/settings_secrets.rs"]
mod tests;
