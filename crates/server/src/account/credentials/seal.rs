//! Seals credentials with a key derived from the server's secret key, so the database alone opens nothing.

use crate::protocol::ShareAsker;
use anyhow::{Result, anyhow, ensure};
use chacha20poly1305::{
    ChaCha20Poly1305, Key, KeyInit, Nonce,
    aead::{Aead, Generate, Payload},
};
use iroh::SecretKey;
use secrecy::{ExposeSecret, SecretBox, SecretString};
use std::fmt;
use thingy_projects::credentials::Slot;

const KEY_CONTEXT: &str = "beep 2026-11-01 credentials at rest";
const ASKER_CONTEXT: &str = "thingy-share-asker/1";
const NONCE_LEN: usize = 12;
/// The Poly1305 tag every sealed value ends with.
const TAG_LEN: usize = 16;

/// Associated data for a sealed value, so it does not open on another row, user or slot.
pub struct Owner<'a> {
    /// The user's key in the store.
    pub user: &'a str,
    pub slot: &'a Slot,
    /// The credential's row id.
    pub id: &'a str,
}

impl Owner<'_> {
    fn aad(&self) -> Vec<u8> {
        let slot = match self.slot {
            Slot::GitHub => "github".to_owned(),
            Slot::Forgejo(url) => format!("forgejo {url}"),
            Slot::ApiKey(provider) => format!("api_key {}", provider.as_ref()),
            Slot::AgentToken(agent) => format!("agent_token {}", agent.as_ref()),
        };
        // NUL never occurs in any of them, so the parts cannot run together.
        [self.user, &slot, self.id].join("\0").into_bytes()
    }
}

/// Associated data for a user's secret for commands, so it does not open
/// as another row, user or name, or as a credential.
pub struct SecretOwner<'a> {
    pub user: &'a str,
    pub name: &'a str,
    /// The secret's row id.
    pub id: &'a str,
}

impl SecretOwner<'_> {
    fn aad(&self) -> Vec<u8> {
        // Four parts where a credential's have three, so the two never match.
        ["command secret", self.user, self.name, self.id]
            .join("\0")
            .into_bytes()
    }
}

/// Associated data for a user's integration key (such as Composio), so it does
/// not open as another user, provider, credential or command secret.
pub struct IntegrationOwner<'a> {
    pub user: &'a str,
    pub provider: &'a str,
}

impl IntegrationOwner<'_> {
    fn aad(&self) -> Vec<u8> {
        ["user integration", self.user, self.provider]
            .join("\0")
            .into_bytes()
    }
}

/// Associated data for a server-wide model provider credential (such as
/// ChatGPT OAuth or OpenRouter OAuth), so it never opens as a user credential.
pub struct ServerAuthOwner<'a> {
    pub provider: &'a str,
}

impl ServerAuthOwner<'_> {
    fn aad(&self) -> Vec<u8> {
        ["server provider auth", self.provider]
            .join("\0")
            .into_bytes()
    }
}

/// Associated data for a value of a share the user opened. It names the hash of
/// the share's secret and no user, so an account merge moves it as it is.
pub(crate) struct ShareOwner<'a> {
    pub(crate) value: ShareValue,
    pub(crate) secret_hash: &'a [u8],
}

/// What is sealed of a share.
#[derive(Clone, Copy)]
pub(crate) enum ShareValue {
    Secret,
    Nonce,
}

impl ShareOwner<'_> {
    fn aad(&self) -> Vec<u8> {
        let value = match self.value {
            ShareValue::Secret => "share secret",
            ShareValue::Nonce => "share nonce",
        };
        [value, &hex::encode(self.secret_hash)]
            .join("\0")
            .into_bytes()
    }
}

pub struct CredentialKey(SecretBox<[u8; 32]>);

impl CredentialKey {
    /// The key for the server whose identity is `server`, deterministically.
    pub fn derive(server: &SecretKey) -> Self {
        let key = blake3::derive_key(KEY_CONTEXT, &server.to_bytes());
        Self(SecretBox::new(Box::new(key)))
    }

    /// A throwaway key; what it seals is lost when the process ends.
    pub fn random() -> Self {
        Self(SecretBox::new(Box::new(<[u8; 32]>::generate())))
    }

    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(&Key::from(*self.0.expose_secret()))
    }

    /// `plain` sealed for `owner`: a fresh nonce, then the ciphertext.
    pub fn seal(&self, owner: &Owner<'_>, plain: &SecretString) -> Result<Vec<u8>> {
        self.seal_for(&owner.aad(), plain)
    }

    fn seal_for(&self, aad: &[u8], plain: &SecretString) -> Result<Vec<u8>> {
        let nonce = <[u8; NONCE_LEN]>::try_generate()?;
        let sealed = self
            .cipher()
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plain.expose_secret().as_bytes(),
                    aad,
                },
            )
            .map_err(|_| anyhow!("sealing a credential failed"))?;
        let mut out = nonce.to_vec();
        out.extend(sealed);
        Ok(out)
    }

    /// What `seal` sealed for `owner`.
    pub fn open(&self, owner: &Owner<'_>, sealed: &[u8]) -> Result<SecretString> {
        self.open_for(&owner.aad(), sealed, &format!("credential {}", owner.id))
    }

    /// A secret for commands, sealed for `owner`.
    pub fn seal_secret(&self, owner: &SecretOwner<'_>, plain: &SecretString) -> Result<Vec<u8>> {
        self.seal_for(&owner.aad(), plain)
    }

    /// What `seal_secret` sealed for `owner`.
    pub fn open_secret(&self, owner: &SecretOwner<'_>, sealed: &[u8]) -> Result<SecretString> {
        self.open_for(&owner.aad(), sealed, &format!("secret {}", owner.name))
    }

    /// An integration key, sealed for `owner`.
    pub fn seal_integration(
        &self,
        owner: &IntegrationOwner<'_>,
        plain: &SecretString,
    ) -> Result<Vec<u8>> {
        self.seal_for(&owner.aad(), plain)
    }

    /// What `seal_integration` sealed for `owner`.
    pub fn open_integration(
        &self,
        owner: &IntegrationOwner<'_>,
        sealed: &[u8],
    ) -> Result<SecretString> {
        self.open_for(
            &owner.aad(),
            sealed,
            &format!("integration {}", owner.provider),
        )
    }

    /// A server-wide model provider credential, sealed for `owner`.
    pub fn seal_server_auth(
        &self,
        owner: &ServerAuthOwner<'_>,
        plain: &SecretString,
    ) -> Result<Vec<u8>> {
        self.seal_for(&owner.aad(), plain)
    }

    /// What `seal_server_auth` sealed for `owner`.
    pub fn open_server_auth(
        &self,
        owner: &ServerAuthOwner<'_>,
        sealed: &[u8],
    ) -> Result<SecretString> {
        self.open_for(
            &owner.aad(),
            sealed,
            &format!("server provider auth {}", owner.provider),
        )
    }

    /// A value of a share, sealed for `owner`.
    pub(crate) fn seal_share(&self, owner: &ShareOwner<'_>, value: &[u8; 32]) -> Result<Vec<u8>> {
        self.seal_for(&owner.aad(), &SecretString::from(hex::encode(value)))
    }

    /// What this server calls `user` to the sender of the share whose secret has
    /// `secret_hash`. Without this key it says nothing of them.
    pub(crate) fn share_asker(&self, user: &str, secret_hash: &[u8]) -> ShareAsker {
        let mut hasher = blake3::Hasher::new_derive_key(ASKER_CONTEXT);
        hasher.update(self.0.expose_secret());
        // Always as long, so it does not run into the user.
        hasher.update(secret_hash);
        hasher.update(user.as_bytes());
        ShareAsker(hasher.finalize().into())
    }

    /// What `seal_share` sealed for `owner`.
    pub(crate) fn open_share(&self, owner: &ShareOwner<'_>, sealed: &[u8]) -> Result<[u8; 32]> {
        let text = self.open_for(&owner.aad(), sealed, "a share's value")?;
        let mut value = [0; 32];
        hex::decode_to_slice(text.expose_secret(), &mut value)?;
        Ok(value)
    }

    fn open_for(&self, aad: &[u8], sealed: &[u8], id: &str) -> Result<SecretString> {
        ensure!(
            sealed.len() >= NONCE_LEN + TAG_LEN,
            "a sealed credential is too short"
        );
        let (nonce, sealed) = sealed.split_at(NONCE_LEN);
        let plain = self
            .cipher()
            .decrypt(&Nonce::try_from(nonce)?, Payload { msg: sealed, aad })
            .map_err(|_| anyhow!("{id} was sealed with another key or for another owner"))?;
        let plain = String::from_utf8(plain).map_err(|_| anyhow!("{id} is not text"))?;
        Ok(SecretString::from(plain))
    }
}

impl fmt::Debug for CredentialKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CredentialKey(hidden)")
    }
}

#[cfg(test)]
#[path = "../../tests/account_credentials_seal.rs"]
mod tests;
