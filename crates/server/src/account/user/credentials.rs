//! The user's sealed credentials, GitHub accounts and git logins.

use super::User;
use anyhow::{Context, Result, bail};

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
        let mut rows = self.store.secrets(&self.key, key).await?;
        let local_names: std::collections::HashSet<String> =
            rows.iter().map(|row| row.name.clone()).collect();

        for row in self.onepassword_secret_rows().await {
            if !local_names.contains(&row.name) {
                rows.push(row);
            }
        }

        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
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

    /// Allows secret `name` on `hosts` for good; `false` when there is none.
    pub async fn allow_secret(
        &self,
        name: &str,
        hosts: &[crate::vault::HostPattern],
    ) -> Result<bool> {
        self.store.allow_secret(&self.key, name, hosts).await
    }

    /// The hosts the user allowed each secret for with Always.
    pub async fn secret_allows(&self) -> Result<Vec<crate::store::SecretAllow>> {
        self.store.secret_allows(&self.key).await
    }

    /// Takes back the Always of secret `name` on `host`; `false` when there was none.
    pub async fn forget_secret_allow(&self, name: &str, host: &str) -> Result<bool> {
        self.store.forget_secret_allow(&self.key, name, host).await
    }

    /// The user's locally saved secrets that open, with their values.
    /// 1Password secrets are never opened here; they are revealed on demand when leased.
    pub async fn open_secrets(
        &self,
        key: &crate::account::credentials::CredentialKey,
    ) -> Result<Vec<crate::store::OpenedSecret>> {
        self.store.open_secrets(&self.key, key).await
    }

    /// The user's secrets with their hosts, without their values.
    pub(crate) async fn saved_secrets(&self) -> Result<Vec<crate::store::SecretRow>> {
        self.secrets(&self.credential_key).await
    }

    /// Opens the secrets `names`, from 1Password too, leaving out those the user does not have.
    pub(crate) async fn open_named(
        &self,
        names: &[&crate::vault::SecretName],
    ) -> Result<Vec<crate::store::OpenedSecret>> {
        let mut saved = self.open_secrets(&self.credential_key).await?;
        let mut onepassword: Option<Vec<crate::apps::onepassword::OnePasswordItem>> = None;
        let mut opened = Vec::new();

        for name in names {
            if let Some(at) = saved.iter().position(|secret| secret.name == **name) {
                opened.push(saved.swap_remove(at));
                continue;
            }

            let items = match onepassword.as_ref() {
                Some(items) => items,
                None => onepassword.insert(self.onepassword_items().await),
            };
            let Some(item) = items.iter().find(|item| item.name == **name) else {
                continue;
            };
            let value = self
                .reveal_onepassword_secret(&item.item_id, &item.vault_id)
                .await
                .with_context(|| format!("Unable to read {name} from 1Password"))?;
            opened.push(crate::store::OpenedSecret {
                name: item.name.clone(),
                value,
                hosts: item.hosts.clone(),
            });
        }

        Ok(opened)
    }

    /// A lease of the secrets `names`, live until dropped; `None` for no names.
    pub(crate) async fn lease_secrets(
        &self,
        names: &[crate::vault::SecretName],
    ) -> Result<Option<crate::vault::Lease>> {
        if names.is_empty() {
            return Ok(None);
        }

        let opened = self.open_named(&names.iter().collect::<Vec<_>>()).await?;

        if let Some(name) = names
            .iter()
            .find(|name| !opened.iter().any(|secret| secret.name == **name))
        {
            bail!("It needs the secret {name}, which is not in Settings > Secrets");
        }

        let grants = opened
            .into_iter()
            .map(|secret| crate::vault::proxy::Grant {
                name: secret.name,
                value: secret.value,
                hosts: secret.hosts,
            })
            .collect();
        let proxy = self
            .vault
            .get()
            .await
            .context("Thingy's secrets proxy is not running on this server")?;
        Ok(Some(proxy.lease(grants)))
    }

    /// `false` when the user has no credential `id`.
    pub async fn remove_credential(&self, id: &str) -> Result<bool> {
        self.store.remove_credential(&self.key, id).await
    }
}
