//! The user's secrets for commands, sealed (see `crate::vault`). Values go
//! in and are opened only for the secrets proxy and the scrub; listing never
//! returns them.

use super::Store;
use crate::{
    account::{
        credentials::{CredentialKey, SecretOwner},
        user::UserKey,
    },
    vault::{HostPattern, SecretName},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

/// A secret as the apps see it: everything but the value.
#[derive(Debug, Clone, PartialEq)]
pub struct SecretRow {
    /// As stored; a name this server no longer takes is still listed, unreadable.
    pub name: String,
    pub hosts: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Its value no longer opens, or its name or hosts are no longer taken.
    pub unreadable: bool,
    /// Where the secret comes from when not stored locally, such as `1Password`.
    pub source: Option<String>,
}

/// A secret opened for a command.
pub struct OpenedSecret {
    pub name: SecretName,
    pub hosts: Vec<HostPattern>,
    pub value: SecretString,
}

/// A host the user allowed a secret for with Always.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretAllow {
    /// The secret's name.
    pub name: String,
    /// One of its hosts, as written there.
    pub host: String,
    pub created_at: DateTime<Utc>,
}

/// A change to a secret: `None` keeps that part.
pub struct SecretChange<'a> {
    pub hosts: Option<&'a [HostPattern]>,
    pub value: Option<&'a SecretString>,
}

const SHOWN: &str = "id, name, hosts, secret, created_at, updated_at";

impl Store {
    /// Seals and saves a new secret; `None` when the user has one by that name.
    pub(crate) async fn add_secret(
        &self,
        user: &UserKey,
        key: &CredentialKey,
        name: &SecretName,
        value: &SecretString,
        hosts: &[HostPattern],
    ) -> Result<Option<SecretRow>> {
        let id = Uuid::new_v4().simple().to_string();
        let sealed = key.seal_secret(&owner(user, name.as_ref(), &id), value)?;
        let row = sqlx::query(&format!(
            "INSERT INTO secrets (id, user_id, name, hosts, secret) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (user_id, name) DO NOTHING
             RETURNING {SHOWN}"
        ))
        .bind(&id)
        .bind(user.as_ref())
        .bind(name.as_ref())
        .bind(texts(hosts))
        .bind(sealed)
        .fetch_optional(&self.pool)
        .await?;

        row.map(|row| shown(&row, user, key)).transpose()
    }

    /// The user's secrets by name, marking ones that no longer open.
    pub(crate) async fn secrets(
        &self,
        user: &UserKey,
        key: &CredentialKey,
    ) -> Result<Vec<SecretRow>> {
        let rows = sqlx::query(&format!(
            "SELECT {SHOWN} FROM secrets WHERE user_id=$1 ORDER BY name"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(|row| shown(row, user, key)).collect()
    }

    /// Changes the secret `name`; `None` when the user has none by that name.
    pub(crate) async fn update_secret(
        &self,
        user: &UserKey,
        key: &CredentialKey,
        name: &str,
        change: SecretChange<'_>,
    ) -> Result<Option<SecretRow>> {
        let mut tx = self.pool.begin().await?;
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM secrets WHERE user_id=$1 AND name=$2 FOR UPDATE")
                .bind(user.as_ref())
                .bind(name)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(id) = id else {
            return Ok(None);
        };

        if let Some(hosts) = change.hosts {
            sqlx::query("UPDATE secrets SET hosts=$2, updated_at=now() WHERE id=$1")
                .bind(&id)
                .bind(texts(hosts))
                .execute(&mut *tx)
                .await?;
            // An allow goes with a host the secret no longer lists.
            sqlx::query("DELETE FROM secret_allows WHERE secret_id=$1 AND NOT host = ANY($2)")
                .bind(&id)
                .bind(texts(hosts))
                .execute(&mut *tx)
                .await?;
        }

        if let Some(value) = change.value {
            let sealed = key.seal_secret(&owner(user, name, &id), value)?;
            sqlx::query("UPDATE secrets SET secret=$2, updated_at=now() WHERE id=$1")
                .bind(&id)
                .bind(sealed)
                .execute(&mut *tx)
                .await?;
        }

        let row = sqlx::query(&format!("SELECT {SHOWN} FROM secrets WHERE id=$1"))
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        shown(&row, user, key).map(Some)
    }

    /// `false` when the user has no secret `name`.
    pub(crate) async fn delete_secret(&self, user: &UserKey, name: &str) -> Result<bool> {
        let deleted = sqlx::query("DELETE FROM secrets WHERE user_id=$1 AND name=$2")
            .bind(user.as_ref())
            .bind(name)
            .execute(&self.pool)
            .await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// Allows secret `name` on `hosts` for good, in every chat, routine
    /// and agent. Hosts it does not list are left out; `false` when the user
    /// has no secret `name`.
    pub(crate) async fn allow_secret(
        &self,
        user: &UserKey,
        name: &str,
        hosts: &[HostPattern],
    ) -> Result<bool> {
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM secrets WHERE user_id=$1 AND name=$2")
                .bind(user.as_ref())
                .bind(name)
                .fetch_optional(&self.pool)
                .await?;
        let Some(id) = id else {
            return Ok(false);
        };

        sqlx::query(
            "INSERT INTO secret_allows (secret_id, host)
             SELECT s.id, h.host FROM secrets s, unnest($2::text[]) AS h(host)
             WHERE s.id=$1 AND h.host = ANY(s.hosts)
             ON CONFLICT DO NOTHING",
        )
        .bind(&id)
        .bind(texts(hosts))
        .execute(&self.pool)
        .await?;

        Ok(true)
    }

    /// The hosts the user allowed each secret for with Always, by name and host.
    pub(crate) async fn secret_allows(&self, user: &UserKey) -> Result<Vec<SecretAllow>> {
        let rows = sqlx::query(
            "SELECT s.name, a.host, a.created_at FROM secret_allows a
             JOIN secrets s ON s.id = a.secret_id
             WHERE s.user_id=$1 ORDER BY s.name, a.host",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|row| {
                Ok(SecretAllow {
                    name: row.try_get("name")?,
                    host: row.try_get("host")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    /// Takes back the Always of secret `name` on `host`, so its next use
    /// asks again; `false` when there was none.
    pub(crate) async fn forget_secret_allow(
        &self,
        user: &UserKey,
        name: &str,
        host: &str,
    ) -> Result<bool> {
        let deleted = sqlx::query(
            "DELETE FROM secret_allows a USING secrets s
             WHERE a.secret_id = s.id AND s.user_id=$1 AND s.name=$2 AND a.host=$3",
        )
        .bind(user.as_ref())
        .bind(name)
        .bind(host)
        .execute(&self.pool)
        .await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// The user's secrets that open, with their values, by name.
    pub(crate) async fn open_secrets(
        &self,
        user: &UserKey,
        key: &CredentialKey,
    ) -> Result<Vec<OpenedSecret>> {
        let rows = sqlx::query(&format!(
            "SELECT {SHOWN} FROM secrets WHERE user_id=$1 ORDER BY name"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;

        let mut opened = Vec::new();

        for row in &rows {
            match open(row, user, key) {
                Ok(secret) => opened.push(secret),
                Err(error) => log::warn!("a secret does not open: {error:#}"),
            }
        }

        Ok(opened)
    }
}

fn owner<'a>(user: &'a UserKey, name: &'a str, id: &'a str) -> SecretOwner<'a> {
    SecretOwner {
        user: user.as_ref(),
        name,
        id,
    }
}

fn texts(hosts: &[HostPattern]) -> Vec<String> {
    hosts.iter().map(ToString::to_string).collect()
}

/// The row, with its value, name and hosts checked.
fn open(row: &PgRow, user: &UserKey, key: &CredentialKey) -> Result<OpenedSecret> {
    let id: String = row.try_get("id")?;
    let name: String = row.try_get("name")?;
    let hosts: Vec<String> = row.try_get("hosts")?;
    let sealed: Vec<u8> = row.try_get("secret")?;
    let value = key.open_secret(&owner(user, &name, &id), &sealed)?;

    Ok(OpenedSecret {
        name: name.parse()?,
        hosts: hosts
            .iter()
            .map(|host| host.parse())
            .collect::<Result<_, _>>()?,
        value,
    })
}

fn shown(row: &PgRow, user: &UserKey, key: &CredentialKey) -> Result<SecretRow> {
    Ok(SecretRow {
        name: row.try_get("name")?,
        hosts: row.try_get("hosts")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
        unreadable: open(row, user, key).is_err(),
        source: None,
    })
}

/// Reseals `source`'s secrets for `target`, for a merge.
pub(super) async fn reseal_secrets_for(
    tx: &mut PgConnection,
    key: &CredentialKey,
    source: &str,
    target: &str,
) -> Result<()> {
    let rows = sqlx::query("SELECT id, name, secret FROM secrets WHERE user_id=$1")
        .bind(source)
        .fetch_all(&mut *tx)
        .await?;

    for row in &rows {
        let id: String = row.try_get("id")?;
        let name: String = row.try_get("name")?;
        let sealed: Vec<u8> = row.try_get("secret")?;
        let from = SecretOwner {
            user: source,
            name: &name,
            id: &id,
        };
        let to = SecretOwner {
            user: target,
            name: &name,
            id: &id,
        };
        let resealed = key
            .open_secret(&from, &sealed)
            .and_then(|value| key.seal_secret(&to, &value));

        match resealed {
            Ok(resealed) => {
                sqlx::query("UPDATE secrets SET secret=$2 WHERE id=$1")
                    .bind(&id)
                    .bind(resealed)
                    .execute(&mut *tx)
                    .await?;
            }
            Err(e) => log::warn!("secret {id} not resealed for the merge: {e:#}"),
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/store_secrets.rs"]
mod tests;
