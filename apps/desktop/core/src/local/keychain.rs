//! The keys the local server uses, kept in the macOS Keychain: the model key
//! it needs and the optional keys of the features that call other services.
//! They are read only to start the server and never logged.
//!
//! `THINGY_LOCAL_<NAME>_KEY` (such as `THINGY_LOCAL_OPENROUTER_KEY`), when
//! set, stands in for the Keychain: a build signed ad hoc is a new app to the
//! Keychain after every rebuild, which then asks before it hands a key over.

use anyhow::Result;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::env;
use strum::{EnumIter, IntoEnumIterator, IntoStaticStr};

/// The Keychain items' service; each key is an account in it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SERVICE: &str = "com.flashmind.thingy.desktop.local-server";
/// `errSecItemNotFound`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const NOT_FOUND: i32 = -25300;

/// A key the local server can be given, by its Keychain account.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, EnumIter, IntoStaticStr,
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab-case")]
pub enum LocalKey {
    /// The model key, without which the server does not start.
    Openrouter,
    /// Connected apps.
    Composio,
    /// Web search and reading pages.
    Firecrawl,
    /// Live voice's hearing and speech.
    Elevenlabs,
}

impl LocalKey {
    /// The keys a server starts without.
    pub fn optional() -> impl Iterator<Item = LocalKey> {
        LocalKey::iter().filter(|key| *key != LocalKey::Openrouter)
    }

    fn account(self) -> &'static str {
        self.into()
    }

    fn variable(self) -> String {
        format!("THINGY_LOCAL_{}_KEY", self.account().to_uppercase())
    }

    /// The key from its variable, None when it is not set.
    fn env_value(self) -> Option<SecretString> {
        env::var(self.variable())
            .ok()
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
            .map(SecretString::from)
    }
}

/// The saved key, None when there is none. The Keychain may ask the user
/// first, so this is never called on the main thread.
#[cfg(target_os = "macos")]
pub fn load(key: LocalKey) -> Result<Option<SecretString>> {
    use security_framework::passwords::get_generic_password;

    if let Some(value) = key.env_value() {
        return Ok(Some(value));
    }

    match get_generic_password(SERVICE, key.account()) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|_| anyhow::anyhow!("the saved {} key is not text", key.account()))?;
            Ok(Some(SecretString::from(text)))
        }
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(anyhow::anyhow!(
            "reading the {} key from the Keychain: {e}",
            key.account()
        )),
    }
}

/// Whether a key is saved, from the item's attributes alone, which the
/// Keychain gives without asking.
#[cfg(target_os = "macos")]
pub fn exists(key: LocalKey) -> bool {
    use security_framework::item::{ItemClass, ItemSearchOptions};

    if key.env_value().is_some() {
        return true;
    }

    match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(key.account())
        .load_attributes(true)
        .limit(1)
        .search()
    {
        Ok(found) => !found.is_empty(),
        Err(e) if e.code() == NOT_FOUND => false,
        Err(e) => {
            log::warn!("looking for the {} key in the Keychain: {e}", key.account());
            false
        }
    }
}

/// Saves the key in place of the one before.
#[cfg(target_os = "macos")]
pub fn save(key: LocalKey, value: &SecretString) -> Result<()> {
    use secrecy::ExposeSecret;
    use security_framework::passwords::set_generic_password;

    set_generic_password(SERVICE, key.account(), value.expose_secret().as_bytes())
        .map_err(|e| anyhow::anyhow!("saving the {} key in the Keychain: {e}", key.account()))
}

/// Removes the saved key; none saved is fine.
#[cfg(target_os = "macos")]
pub fn delete(key: LocalKey) -> Result<()> {
    use security_framework::passwords::delete_generic_password;

    match delete_generic_password(SERVICE, key.account()) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == NOT_FOUND => Ok(()),
        Err(e) => Err(anyhow::anyhow!(
            "removing the {} key from the Keychain: {e}",
            key.account()
        )),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn load(key: LocalKey) -> Result<Option<SecretString>> {
    Ok(key.env_value())
}

#[cfg(not(target_os = "macos"))]
pub fn exists(key: LocalKey) -> bool {
    key.env_value().is_some()
}

#[cfg(not(target_os = "macos"))]
pub fn save(_key: LocalKey, _value: &SecretString) -> Result<()> {
    anyhow::bail!("the local server runs on a Mac only")
}

#[cfg(not(target_os = "macos"))]
pub fn delete(_key: LocalKey) -> Result<()> {
    anyhow::bail!("the local server runs on a Mac only")
}
