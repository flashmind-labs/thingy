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

    /// `false` when the user has no credential `id`.
    pub async fn remove_credential(&self, id: &str) -> Result<bool> {
        self.store.remove_credential(&self.key, id).await
    }

    /// The user's API keys, opened.
    pub(crate) async fn api_keys(
        &self,
        key: &crate::account::credentials::CredentialKey,
    ) -> Result<Vec<crate::store::ApiKey>> {
        self.store.api_keys(&self.key, key).await
    }
}
