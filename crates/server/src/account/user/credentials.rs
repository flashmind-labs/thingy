//! The user's sealed credentials, GitHub accounts and git logins.

use super::User;
use anyhow::Result;

impl User {
    /// The user's credentials, without their secrets.
    pub async fn credentials(
        &self,
        key: &crate::account::credentials::CredentialKey,
    ) -> Result<Vec<crate::store::CredentialRow>> {
        self.store.credentials(&self.key, key).await
    }

    /// Seals and saves a credential, replacing the one in its slot.
    pub async fn save_credential(
        &self,
        key: &crate::account::credentials::CredentialKey,
        new: crate::store::NewCredential<'_>,
    ) -> Result<crate::store::CredentialRow> {
        self.store.save_credential(&self.key, key, new).await
    }

    /// Seals and saves a GitHub token as the account it signs in as.
    pub async fn save_github_account(
        &self,
        key: &crate::account::credentials::CredentialKey,
        new: crate::store::NewGitHubAccount<'_>,
    ) -> Result<crate::store::GitHubAccountRow> {
        self.store.save_github_account(&self.key, key, new).await
    }

    /// The user's secrets for commands, without their values.
    pub async fn secrets(
        &self,
        key: &crate::account::credentials::CredentialKey,
    ) -> Result<Vec<crate::store::SecretRow>> {
        self.store.secrets(&self.key, key).await
    }

    /// Seals and saves a new secret; `None` when one has its name.
    pub async fn add_secret(
        &self,
        key: &crate::account::credentials::CredentialKey,
        name: &crate::vault::SecretName,
        value: &secrecy::SecretString,
        hosts: &[crate::vault::HostPattern],
    ) -> Result<Option<crate::store::SecretRow>> {
        self.store
            .add_secret(&self.key, key, name, value, hosts)
            .await
    }

    /// Changes the secret `name`; `None` when there is none.
    pub async fn update_secret(
        &self,
        key: &crate::account::credentials::CredentialKey,
        name: &str,
        change: crate::store::SecretChange<'_>,
    ) -> Result<Option<crate::store::SecretRow>> {
        self.store.update_secret(&self.key, key, name, change).await
    }

    /// `false` when the user has no secret `name`.
    pub async fn delete_secret(&self, name: &str) -> Result<bool> {
        self.store.delete_secret(&self.key, name).await
    }

    /// The user's secrets that open, with their values.
    pub async fn open_secrets(
        &self,
        key: &crate::account::credentials::CredentialKey,
    ) -> Result<Vec<crate::store::OpenedSecret>> {
        self.store.open_secrets(&self.key, key).await
    }

    /// `false` when the user has no credential `id`.
    pub async fn remove_credential(&self, id: &str) -> Result<bool> {
        self.store.remove_credential(&self.key, id).await
    }
}
