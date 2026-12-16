//! The model key the local server uses, kept in the macOS Keychain. It is
//! read only to start the server and never logged.
//!
//! `THINGY_LOCAL_OPENROUTER_KEY`, when set, stands in for the Keychain: a
//! build signed ad hoc is a new app to the Keychain after every rebuild, which
//! then asks before it hands the key over.

use anyhow::Result;
use secrecy::SecretString;
use std::env;

/// The Keychain item: this service, this account.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SERVICE: &str = "com.flashmind.thingy.desktop.local-server";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const ACCOUNT: &str = "openrouter";
/// `errSecItemNotFound`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const NOT_FOUND: i32 = -25300;
const VARIABLE: &str = "THINGY_LOCAL_OPENROUTER_KEY";

/// The key from the variable, None when it is not set.
fn from_env() -> Option<SecretString> {
    env::var(VARIABLE)
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .map(SecretString::from)
}

/// The saved key, None when there is none. The Keychain may ask the user
/// first, so this is never called on the main thread.
#[cfg(target_os = "macos")]
pub fn load() -> Result<Option<SecretString>> {
    use security_framework::passwords::get_generic_password;

    if let Some(key) = from_env() {
        return Ok(Some(key));
    }

    match get_generic_password(SERVICE, ACCOUNT) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|_| anyhow::anyhow!("the saved model key is not text"))?;
            Ok(Some(SecretString::from(text)))
        }
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(anyhow::anyhow!(
            "reading the model key from the Keychain: {e}"
        )),
    }
}

/// Whether a key is saved, from the item's attributes alone, which the
/// Keychain gives without asking.
#[cfg(target_os = "macos")]
pub fn exists() -> bool {
    use security_framework::item::{ItemClass, ItemSearchOptions};

    if from_env().is_some() {
        return true;
    }

    match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(ACCOUNT)
        .load_attributes(true)
        .limit(1)
        .search()
    {
        Ok(found) => !found.is_empty(),
        Err(e) if e.code() == NOT_FOUND => false,
        Err(e) => {
            log::warn!("looking for the model key in the Keychain: {e}");
            false
        }
    }
}

/// Saves the key in place of the one before.
#[cfg(target_os = "macos")]
pub fn save(key: &SecretString) -> Result<()> {
    use secrecy::ExposeSecret;
    use security_framework::passwords::set_generic_password;

    set_generic_password(SERVICE, ACCOUNT, key.expose_secret().as_bytes())
        .map_err(|e| anyhow::anyhow!("saving the model key in the Keychain: {e}"))
}

#[cfg(not(target_os = "macos"))]
pub fn load() -> Result<Option<SecretString>> {
    Ok(from_env())
}

#[cfg(not(target_os = "macos"))]
pub fn exists() -> bool {
    from_env().is_some()
}

#[cfg(not(target_os = "macos"))]
pub fn save(_key: &SecretString) -> Result<()> {
    anyhow::bail!("the local server runs on a Mac only")
}
