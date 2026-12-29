//! The event listeners users set up (see `crate::routines::listeners`).

use super::Store;
use crate::{
    account::user::UserKey,
    routines::{
        events::Topic,
        listeners::{Rules, Seen, Source},
    },
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow, types::Json};
use uuid::Uuid;

/// One saved listener.
#[derive(Debug, Clone)]
pub struct ListenerRow {
    pub id: Uuid,
    pub user_id: String,
    pub name: String,
    pub source: Source,
    pub rules: Rules,
    /// The event routine its events start.
    pub routine_id: Uuid,
    pub enabled: bool,
    pub seen: Seen,
    pub last_event_at: Option<DateTime<Utc>>,
    /// When its settings last changed.
    pub updated_at: DateTime<Utc>,
}

pub struct NewListener<'a> {
    pub name: &'a str,
    pub source: &'a Source,
    pub rules: &'a Rules,
    pub routine_id: Uuid,
    pub enabled: bool,
}

/// A change to a listener: `None` keeps that part.
#[derive(Default)]
pub struct UpdateListener<'a> {
    pub name: Option<&'a str>,
    /// A new source or new rules forget the values last seen.
    pub source: Option<&'a Source>,
    pub rules: Option<&'a Rules>,
    pub routine_id: Option<Uuid>,
    pub enabled: Option<bool>,
}

const COLUMNS: &str = "l.id, l.user_id, l.name, l.source, l.rules, l.routine_id, l.enabled, \
    l.seen, l.last_event_at, l.updated_at";

fn decode(row: &PgRow) -> Result<ListenerRow> {
    Ok(ListenerRow {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        name: row.try_get("name")?,
        source: row.try_get::<Json<_>, _>("source")?.0,
        rules: row.try_get::<Json<_>, _>("rules")?.0,
        routine_id: row.try_get::<String, _>("routine_id")?.parse()?,
        enabled: row.try_get("enabled")?,
        seen: row.try_get::<Json<_>, _>("seen")?.0,
        last_event_at: row.try_get("last_event_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// The rows this version reads; one it cannot is logged by its error alone and left out.
fn readable(rows: &[PgRow]) -> Vec<ListenerRow> {
    rows.iter()
        .filter_map(|row| {
            decode(row)
                .inspect_err(|_| log::warn!("listeners: a saved listener does not read"))
                .ok()
        })
        .collect()
}

impl Store {
    pub(crate) async fn create_listener(
        &self,
        user: &UserKey,
        new: NewListener<'_>,
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO listeners (id, user_id, name, source, rules, routine_id, enabled)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(user.as_ref())
        .bind(new.name)
        .bind(Json(new.source))
        .bind(Json(new.rules))
        .bind(new.routine_id.to_string())
        .bind(new.enabled)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub(crate) async fn listeners(&self, user: &UserKey) -> Result<Vec<ListenerRow>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM listeners l WHERE l.user_id=$1 ORDER BY l.created_at"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        Ok(readable(&rows))
    }

    /// Every user's listeners that are on and whose routine is on too.
    pub(crate) async fn open_listeners(&self) -> Result<Vec<ListenerRow>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM listeners l
             JOIN crons c ON c.user_id = l.user_id AND c.id = l.routine_id
             WHERE l.enabled AND c.enabled AND c.event_topic=$1 ORDER BY l.created_at"
        ))
        .bind(Topic::Listeners.as_ref())
        .fetch_all(&self.pool)
        .await?;
        Ok(readable(&rows))
    }

    /// `false` when the user has no listener `id`.
    pub(crate) async fn update_listener(
        &self,
        user: &UserKey,
        id: Uuid,
        change: UpdateListener<'_>,
    ) -> Result<bool> {
        let updated = sqlx::query(
            "UPDATE listeners SET name=COALESCE($3, name), routine_id=COALESCE($4, routine_id),
                 enabled=COALESCE($5, enabled), source=COALESCE($6, source),
                 rules=COALESCE($7, rules),
                 -- The count of changes stays, since it keeps new events apart from old ones.
                 seen=CASE WHEN $6::jsonb IS NULL AND $7::jsonb IS NULL THEN seen
                      ELSE seen - 'values' END,
                 updated_at=now()
             WHERE user_id=$1 AND id=$2",
        )
        .bind(user.as_ref())
        .bind(id)
        .bind(change.name)
        .bind(change.routine_id.map(|id| id.to_string()))
        .bind(change.enabled)
        .bind(change.source.map(Json))
        .bind(change.rules.map(Json))
        .execute(&self.pool)
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// `false` when the user has no listener `id`.
    pub(crate) async fn delete_listener(&self, user: &UserKey, id: Uuid) -> Result<bool> {
        let deleted = sqlx::query("DELETE FROM listeners WHERE user_id=$1 AND id=$2")
            .bind(user.as_ref())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// Keeps what listener `row` has seen; `heard` when an event of its was just stored. Nothing
    /// is kept once its settings changed, since those start over.
    pub(crate) async fn save_listener_seen(
        &self,
        row: &ListenerRow,
        seen: &Seen,
        heard: bool,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE listeners SET seen=$2,
                 last_event_at=CASE WHEN $3 THEN now() ELSE last_event_at END
             WHERE id=$1 AND updated_at=$4",
        )
        .bind(row.id)
        .bind(Json(seen))
        .bind(heard)
        .bind(row.updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
