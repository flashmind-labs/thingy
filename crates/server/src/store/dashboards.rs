//! Persistent interactive OpenUI dashboards saved by chat sessions.

use super::{Store, format_time};
use crate::{account::user::UserKey, protocol::Dashboard};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

/// Maximum saved dashboards per user.
pub const MAX_DASHBOARDS: i64 = 50;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_DESCRIPTION_CHARS: usize = 200;
pub const MAX_SOURCE_BYTES: usize = 64_000;

/// One stored dashboard row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardRow {
    pub id: String,
    pub user_id: String,
    pub chat_id: Option<Uuid>,
    pub title: String,
    pub description: String,
    pub source: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl DashboardRow {
    pub fn to_proto(self) -> Dashboard {
        Dashboard {
            id: self.id,
            title: self.title,
            description: self.description,
            source: self.source,
            chat_id: self.chat_id.map(|id| id.to_string()),
            created_at: format_time(self.created_at),
            updated_at: format_time(self.updated_at),
        }
    }
}

/// Parameters for creating or updating a dashboard.
pub struct SaveDashboard<'a> {
    pub id: Option<&'a str>,
    pub chat_id: Option<Uuid>,
    pub title: &'a str,
    pub description: &'a str,
    pub source: &'a str,
}

fn from_row(row: PgRow) -> DashboardRow {
    DashboardRow {
        id: row.get("id"),
        user_id: row.get("user_id"),
        chat_id: row.get("chat_id"),
        title: row.get("title"),
        description: row.get("description"),
        source: row.get("source"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

/// Validates and trims the fields of a dashboard save request.
pub fn validate_fields<'a>(
    title: &'a str,
    description: &'a str,
    source: &'a str,
) -> Result<(&'a str, &'a str, &'a str)> {
    let title = title.trim();
    let description = description.trim();
    let source = source.trim();

    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        bail!("title must be between 1 and {MAX_TITLE_CHARS} characters");
    }

    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        bail!("description must be at most {MAX_DESCRIPTION_CHARS} characters");
    }

    if source.is_empty() || source.len() > MAX_SOURCE_BYTES {
        bail!("source must be between 1 and {MAX_SOURCE_BYTES} bytes");
    }

    Ok((title, description, source))
}

const SELECT_COLS: &str =
    "id, user_id, chat_id, title, description, source, created_at, updated_at";

impl Store {
    /// Lists a user's saved dashboards, most recently updated first.
    pub(crate) async fn list_dashboards(&self, user: &UserKey) -> Result<Vec<DashboardRow>> {
        let rows = sqlx::query(&format!(
            "SELECT {SELECT_COLS} FROM dashboards
             WHERE user_id = $1
             ORDER BY updated_at DESC, created_at DESC"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(from_row).collect())
    }

    /// Fetches one dashboard owned by `user`.
    pub(crate) async fn get_dashboard(
        &self,
        user: &UserKey,
        id: &str,
    ) -> Result<Option<DashboardRow>> {
        let row = sqlx::query(&format!(
            "SELECT {SELECT_COLS} FROM dashboards WHERE user_id = $1 AND id = $2"
        ))
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(from_row))
    }

    /// Creates a new dashboard or updates an existing one owned by `user`.
    pub(crate) async fn save_dashboard(
        &self,
        user: &UserKey,
        save: SaveDashboard<'_>,
    ) -> Result<DashboardRow> {
        let (title, description, source) =
            validate_fields(save.title, save.description, save.source)?;

        if let Some(id) = save.id.map(str::trim).filter(|id| !id.is_empty()) {
            let updated = sqlx::query(&format!(
                "UPDATE dashboards
                 SET title = $3,
                     description = $4,
                     source = $5,
                     chat_id = COALESCE($6, chat_id),
                     updated_at = now()
                 WHERE user_id = $1 AND id = $2
                 RETURNING {SELECT_COLS}"
            ))
            .bind(user.as_ref())
            .bind(id)
            .bind(title)
            .bind(description)
            .bind(source)
            .bind(save.chat_id)
            .fetch_optional(&self.pool)
            .await?;

            if let Some(row) = updated {
                return Ok(from_row(row));
            }

            bail!("no dashboard with id \"{id}\"");
        }

        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM dashboards WHERE user_id = $1")
            .bind(user.as_ref())
            .fetch_one(&self.pool)
            .await?;

        if count >= MAX_DASHBOARDS {
            bail!("you can keep at most {MAX_DASHBOARDS} dashboards; delete one first");
        }

        let id = Uuid::new_v4().to_string();
        let row = sqlx::query(&format!(
            "INSERT INTO dashboards (id, user_id, chat_id, title, description, source)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING {SELECT_COLS}"
        ))
        .bind(&id)
        .bind(user.as_ref())
        .bind(save.chat_id)
        .bind(title)
        .bind(description)
        .bind(source)
        .fetch_one(&self.pool)
        .await?;

        Ok(from_row(row))
    }

    /// Deletes one dashboard owned by `user`.
    pub(crate) async fn delete_dashboard(&self, user: &UserKey, id: &str) -> Result<bool> {
        let affected = sqlx::query("DELETE FROM dashboards WHERE user_id = $1 AND id = $2")
            .bind(user.as_ref())
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();

        Ok(affected > 0)
    }
}
