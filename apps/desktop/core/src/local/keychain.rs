//! The model key the local server uses, kept in the macOS Keychain. It is
//! read only to start the server and never logged.

use anyhow::Result;
use secrecy::SecretString;

/// The Keychain item: this service, this account.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SERVICE: &str = "com.flashmind.thingy.desktop.local-server";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const ACCOUNT: &str = "openrouter";

/// The saved key, None when there is none.
#[cfg(target_os = "macos")]
pub fn load() -> Result<Option<SecretString>> {
    use security_framework::passwords::get_generic_password;
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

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
    Ok(None)
}

#[cfg(not(target_os = "macos"))]
pub fn save(_key: &SecretString) -> Result<()> {
    anyhow::bail!("the local server runs on a Mac only")
}
