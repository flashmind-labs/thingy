//! Secrets for the assistant's commands: listing them by name, adding one,
//! changing its hosts or value, and deleting it. A value passes through
//! once, on its way to the server; nothing here keeps or logs it.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use serde::Serialize;
use thingy_desktop_core::thingy::epoch_ms;
use thingy_proto::{
    AddSecret, ApiError, DeleteSecret, ListSecrets, Secret, SecretText, UpdateSecret,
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
}

impl From<Secret> for SecretView {
    fn from(secret: Secret) -> Self {
        Self {
            name: secret.name,
            hosts: secret.hosts,
            created_at: epoch_ms(secret.created_at),
            updated_at: epoch_ms(secret.updated_at),
            unreadable: secret.unreadable,
        }
    }
}

/// The user's secrets by name; `None` from a server too old to keep them.
#[tauri::command]
pub async fn list_secrets(thingy: Service<'_>) -> Result<Option<Vec<SecretView>>> {
    match thingy.call(ListSecrets {}).await {
        Ok(secrets) => Ok(Some(secrets.into_iter().map(SecretView::from).collect())),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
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
