//! The people the admin invited, and what they may use of the server's keys.

use super::{
    EndedShares, NewKey, Store, chat_shares::end_shares, merge::new_token,
    user_keys::insert_account,
};
use crate::protocol::SharedUse;
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::BTreeSet,
    sync::{PoisonError, RwLock},
    time::Duration,
};
use uuid::Uuid;

/// How long an invitation works.
const INVITE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The `server_settings` key that holds the admin's account id.
pub(super) const OWNER: &str = "owner";

/// Whose settings and ChatGPT sign-in a call runs on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Seat {
    /// The admin's, which are also the server's.
    Admin,
    /// A member's own, by account id.
    Member(String),
}

/// Who the admin is and what they share, read for every use of a server key.
#[derive(Default)]
pub struct Access {
    state: RwLock<AccessState>,
}

#[derive(Default)]
struct AccessState {
    /// The admin's account, once someone claimed the server.
    admin: Option<String>,
    shared: BTreeSet<SharedUse>,
}

impl Access {
    async fn load(pool: &PgPool) -> Result<Self> {
        let admin: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(OWNER)
                .fetch_optional(pool)
                .await?;
        let shared: Vec<String> = sqlx::query_scalar("SELECT use FROM shared_uses")
            .fetch_all(pool)
            .await?;

        Ok(Self {
            state: RwLock::new(AccessState {
                admin: admin.and_then(|value| value.as_str().map(str::to_owned)),
                // One a newer server saved is not shared here.
                shared: shared.iter().filter_map(|name| name.parse().ok()).collect(),
            }),
        })
    }

    pub(crate) fn admin(&self) -> Option<String> {
        self.read().admin.clone()
    }

    pub(crate) fn set_admin(&self, account: &str) {
        self.write().admin = Some(account.to_owned());
    }

    /// Whose settings `user` runs on. A server nobody claimed has no members.
    pub fn seat(&self, user: &str) -> Seat {
        match &self.read().admin {
            Some(admin) if admin != user => Seat::Member(user.to_owned()),
            _ => Seat::Admin,
        }
    }

    pub(crate) fn is_member(&self, user: &str) -> bool {
        self.seat(user) != Seat::Admin
    }

    /// Whether `user` may use the server's keys for `shared_use`.
    pub fn allows(&self, user: &str, shared_use: SharedUse) -> bool {
        !self.is_member(user) || self.is_shared(shared_use)
    }

    pub(crate) fn is_shared(&self, shared_use: SharedUse) -> bool {
        self.read().shared.contains(&shared_use)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, AccessState> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, AccessState> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A person who joined.
#[derive(Debug, Clone)]
pub(crate) struct MemberRow {
    pub user_id: String,
    pub name: String,
    pub joined_at: DateTime<Utc>,
    pub removed_at: Option<DateTime<Utc>>,
    /// What their calls outside their own ChatGPT plan cost in the last 30 days.
    pub cost_usd: f64,
}

/// `user_id, name, joined_at, removed_at, cost_usd` of a member.
type MemberColumns = (String, String, DateTime<Utc>, Option<DateTime<Utc>>, f64);

/// An invitation nobody used yet.
#[derive(Debug, Clone)]
pub(crate) struct InviteRow {
    pub id: Uuid,
    pub name: String,
    pub expires_at: DateTime<Utc>,
}

/// A code just made, kept nowhere else.
pub(crate) struct NewInvite {
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

fn hash(code: &str) -> Vec<u8> {
    Sha256::digest(code.as_bytes()).to_vec()
}

impl Store {
    pub(super) async fn load_access(pool: &PgPool) -> Result<Access> {
        Access::load(pool).await
    }

    /// Who may use what on this server.
    pub fn access(&self) -> &std::sync::Arc<Access> {
        &self.access
    }

    /// Whether `user` joined and was not removed.
    pub(crate) async fn is_active_member(&self, user: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM server_members WHERE user_id=$1 AND removed_at IS NULL)",
        )
        .bind(user)
        .fetch_one(&self.pool)
        .await?)
    }

    pub(crate) async fn members(&self) -> Result<Vec<MemberRow>> {
        let rows: Vec<MemberColumns> = sqlx::query_as(
            "SELECT m.user_id, m.name, m.joined_at, m.removed_at,
                    COALESCE((SELECT SUM(c.cost) FROM model_calls c
                              WHERE c.user_id = m.user_id AND c.model NOT LIKE 'openai:%'
                                AND c.model NOT LIKE 'grok:%'
                                AND c.created_at > now() - interval '30 days'), 0)::float8 AS cost_usd
             FROM server_members m ORDER BY m.joined_at, m.user_id",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(
                |(user_id, name, joined_at, removed_at, cost_usd)| MemberRow {
                    user_id,
                    name,
                    joined_at,
                    removed_at,
                    cost_usd,
                },
            )
            .collect())
    }

    pub(crate) async fn member_invites(&self) -> Result<Vec<InviteRow>> {
        let rows: Vec<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT id, name, expires_at FROM member_invites
             WHERE expires_at > now() ORDER BY created_at, id",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(id, name, expires_at)| InviteRow {
                id,
                name,
                expires_at,
            })
            .collect())
    }

    /// A single-use code that makes an account of their own for a person called `name`.
    pub(crate) async fn invite_member(&self, name: &str) -> Result<NewInvite> {
        let code = new_token();
        let expires_at = Utc::now() + INVITE_TTL;
        sqlx::query("DELETE FROM member_invites WHERE expires_at < now()")
            .execute(&self.pool)
            .await?;
        sqlx::query("INSERT INTO member_invites (code_hash, name, expires_at) VALUES ($1, $2, $3)")
            .bind(hash(&code))
            .bind(name)
            .bind(expires_at)
            .execute(&self.pool)
            .await?;

        Ok(NewInvite { code, expires_at })
    }

    /// Ends an invitation; one already gone is fine.
    pub(crate) async fn cancel_member_invite(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM member_invites WHERE id=$1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The name of the person live `code` invites.
    pub(crate) async fn peek_member_invite(&self, code: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT name FROM member_invites WHERE code_hash=$1 AND expires_at > now()",
        )
        .bind(hash(code))
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Makes a new member account for unlinked `key`, using live `code` up; `None` when the code
    /// is not live or the key already has an account.
    pub(crate) async fn join_as_member(
        &self,
        code: &str,
        key: &NewKey<'_>,
    ) -> Result<Option<String>> {
        let mut tx = self.pool.begin().await?;
        let name: Option<String> = sqlx::query_scalar(
            "DELETE FROM member_invites WHERE code_hash=$1 AND expires_at > now() RETURNING name",
        )
        .bind(hash(code))
        .fetch_optional(&mut *tx)
        .await?;
        let user = Uuid::new_v4().simple().to_string();

        let Some(name) = name else {
            tx.rollback().await?;
            return Ok(None);
        };

        if !insert_account(&mut tx, &user, &key.endpoint).await? {
            // The code stays usable for the person it was meant for.
            tx.rollback().await?;
            return Ok(None);
        }

        sqlx::query("UPDATE user_keys SET name=$2, kind=$3 WHERE endpoint_id=$1")
            .bind(key.endpoint.to_string())
            .bind(key.name)
            .bind(key.kind.as_ref())
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO server_members (user_id, name) VALUES ($1, $2)")
            .bind(&user)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(user))
    }

    /// Ends the access of member `user`, keeping their data but for their shares, which are
    /// returned; `None` for no active member.
    pub(crate) async fn remove_member(&self, user: &str) -> Result<Option<EndedShares>> {
        let mut tx = self.pool.begin().await?;
        let removed = sqlx::query(
            "UPDATE server_members SET removed_at=now() WHERE user_id=$1 AND removed_at IS NULL",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        // Codes for more of their devices die with the access.
        sqlx::query("DELETE FROM account_invites WHERE user_id=$1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        let shares = match removed {
            0 => None,
            _ => Some(end_shares(&mut tx, user).await?),
        };
        tx.commit().await?;
        Ok(shares)
    }

    /// Lets members use `shared_use`, or stops it, from the next call on.
    pub(crate) async fn set_shared_use(&self, shared_use: SharedUse, shared: bool) -> Result<()> {
        let name: &'static str = shared_use.into();

        if shared {
            sqlx::query("INSERT INTO shared_uses (use) VALUES ($1) ON CONFLICT DO NOTHING")
                .bind(name)
                .execute(&self.pool)
                .await?;
            self.access.write().shared.insert(shared_use);
        } else {
            sqlx::query("DELETE FROM shared_uses WHERE use=$1")
                .bind(name)
                .execute(&self.pool)
                .await?;
            self.access.write().shared.remove(&shared_use);
        }

        Ok(())
    }

    /// The ids of `user`'s runs in progress.
    pub(crate) async fn running_runs(&self, user: &str) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM runs WHERE user_id=$1 AND status='running'")
                .bind(user)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Deletes removed member `user` with everything of theirs.
    pub(crate) async fn delete_member(&self, user: &str) -> Result<()> {
        let dashboards: Vec<String> =
            sqlx::query_scalar("SELECT id::text FROM dashboards WHERE user_id=$1")
                .bind(user)
                .fetch_all(&self.pool)
                .await?;
        let mut tx = self.pool.begin().await?;
        let removed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM server_members
                            WHERE user_id=$1 AND removed_at IS NOT NULL)",
        )
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        ensure!(removed, "only a removed member's data is deleted");

        // Their versions kept as history name them too.
        sqlx::query(
            "DELETE FROM memories WHERE id IN
             (SELECT memory_id FROM memory_meta WHERE key IN ('user', 'history_of') AND value=$1)",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?;
        // A chat goes with its last member; one shared with others stays theirs.
        sqlx::query(
            "DELETE FROM chats c
             WHERE EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id=c.id AND m.user_id=$1)
               AND NOT EXISTS (SELECT 1 FROM chat_members m
                               WHERE m.chat_id=c.id AND m.user_id<>$1)",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        // Many tables name the account without referencing it, so nothing of theirs went with
        // it. The catalog lists them all, also ones added later.
        let named: Vec<String> = sqlx::query_scalar(
            "SELECT quote_ident(c.table_name) FROM information_schema.columns c
             JOIN information_schema.tables t USING (table_schema, table_name)
             WHERE c.table_schema = current_schema() AND c.column_name = 'user_id'
               AND t.table_type = 'BASE TABLE'
             ORDER BY 1",
        )
        .fetch_all(&mut *tx)
        .await?;

        for table in named {
            sqlx::query(&format!("DELETE FROM {table} WHERE user_id=$1"))
                .bind(user)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;

        if let Some(folders) = self.dashboard_folders.get() {
            for id in dashboards {
                if let Err(error) = folders.remove(&id).await {
                    log::warn!("dashboards: {error:#}");
                }
            }
        }

        Ok(())
    }
}
