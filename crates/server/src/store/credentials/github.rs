//! Git accounts: GitHub and Forgejo logins and the default among them.

use super::{super::Store, ACCOUNT, GITHUB, GitHubAccountRow, NewGitHubAccount, account_from};
use crate::account::{
    credentials::{CredentialKey, Owner},
    user::UserKey,
};
use anyhow::Result;
use thingy_projects::credentials::Slot;
use uuid::Uuid;

impl Store {
    /// Seals and saves a GitHub token as `new.login`, replacing that login's account; the first account becomes the default.
    pub(crate) async fn save_github_account(
        &self,
        user: &UserKey,
        key: &CredentialKey,
        new: NewGitHubAccount<'_>,
    ) -> Result<GitHubAccountRow> {
        let id = Uuid::new_v4().simple().to_string();
        let owner = Owner {
            user: user.as_ref(),
            slot: &Slot::GitHub,
            id: &id,
        };
        let sealed = key.seal(&owner, new.secret)?;
        let login_key = new.login.to_ascii_lowercase();
        let mut tx = self.pool.begin().await?;
        // One save of a user's accounts at a time, so two first saves do
        // not both become the default.
        sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
            .bind(user.as_ref())
            .execute(&mut *tx)
            .await?;
        let accounts: Vec<(String, bool)> = sqlx::query_as(
            "SELECT provider, is_default FROM credentials WHERE user_id=$1 AND kind=$2",
        )
        .bind(user.as_ref())
        .bind(GITHUB)
        .fetch_all(&mut *tx)
        .await?;
        let known = accounts.iter().any(|(login, _)| *login == login_key);
        let mut default = !accounts.iter().any(|(_, default)| *default);

        if new.replace_default && !known && !default {
            sqlx::query("DELETE FROM credentials WHERE user_id=$1 AND kind=$2 AND is_default")
                .bind(user.as_ref())
                .bind(GITHUB)
                .execute(&mut *tx)
                .await?;
            default = true;
        }

        let row = sqlx::query(&format!(
            "INSERT INTO credentials (id, user_id, kind, provider, host_url, env_var, to_machines,
                 last4, account, secret, is_default, orgs)
             VALUES ($1, $2, $3, $4, '', $5, true, $6, $7, $8, $9, $10)
             ON CONFLICT (user_id, kind, provider, host_url) DO UPDATE SET id=excluded.id,
                 env_var=excluded.env_var, to_machines=true, last4=excluded.last4,
                 account=excluded.account, secret=excluded.secret, orgs=excluded.orgs,
                 is_default=credentials.is_default OR excluded.is_default, created_at=now()
             RETURNING {ACCOUNT}"
        ))
        .bind(&id)
        .bind(user.as_ref())
        .bind(GITHUB)
        .bind(&login_key)
        .bind(Slot::GitHub.env_var().unwrap_or_default())
        .bind(new.last4)
        .bind(new.login)
        .bind(sealed)
        .bind(default)
        .bind(new.orgs)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        account_from(&row, false)
    }
}
