//! Skills Thingy learned with earlier versions, and each chat's skill review progress.

use super::Store;
use crate::account::user::UserKey;
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, Row, postgres::PgRow};
use std::time::Duration;
use uuid::Uuid;

/// The most skills one user keeps.
pub const SKILL_LIMIT: i64 = 100;

/// Versions kept per skill for undo.
const VERSIONS_KEPT: i64 = 10;

/// A skill as the store keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillRow {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub body: String,
    pub enabled: bool,
    pub uses: i32,
    pub last_used: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    pub edited: bool,
    /// Whether an earlier version is kept.
    pub can_undo: bool,
    /// When it was switched off for going unused; `None` otherwise.
    pub retired_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewSkill<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub body: &'a str,
    /// The user asked for it, so it is never retired.
    pub by_user: bool,
}

/// What to change in a skill; `None` keeps it.
#[derive(Debug, Clone, Copy, Default)]
pub struct SkillPatch<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub body: Option<&'a str>,
    pub enabled: Option<bool>,
}

impl SkillPatch<'_> {
    fn changes_text(&self) -> bool {
        self.name.is_some() || self.description.is_some() || self.body.is_some()
    }
}

/// A chat's place in its skill reviews after counting a turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Review {
    /// Turns since the last review, this one included.
    pub turns: i32,
    /// When the last review was; `None` before the first.
    pub since: Option<DateTime<Utc>>,
}

const COLUMNS: &str = "s.id, s.name, s.description, s.body, s.enabled, \
    s.uses, s.last_used, s.updated_at, s.edited, \
    EXISTS (SELECT 1 FROM skill_versions v WHERE v.skill_id = s.id), s.retired_at";

const FROM: &str = "skills s";

/// Skills the user may see and change: their own.
const VISIBLE: &str = "s.user_id = $1";

fn skill_from(row: &PgRow) -> Result<SkillRow> {
    Ok(SkillRow {
        id: row.try_get(0)?,
        name: row.try_get(1)?,
        description: row.try_get(2)?,
        body: row.try_get(3)?,
        enabled: row.try_get(4)?,
        uses: row.try_get(5)?,
        last_used: row.try_get(6)?,
        updated_at: row.try_get(7)?,
        edited: row.try_get(8)?,
        can_undo: row.try_get(9)?,
        retired_at: row.try_get(10)?,
    })
}

/// Keeps what skill `id` says now as its newest earlier version.
async fn save_version(tx: &mut PgConnection, id: Uuid) -> Result<()> {
    sqlx::query(
        "INSERT INTO skill_versions (skill_id, name, description, body, edited)
         SELECT id, name, description, body, edited FROM skills WHERE id = $1",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM skill_versions WHERE skill_id = $1 AND seq NOT IN
         (SELECT seq FROM skill_versions WHERE skill_id = $1 ORDER BY seq DESC LIMIT $2)",
    )
    .bind(id)
    .bind(VERSIONS_KEPT)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn skill_by_id(tx: &mut PgConnection, id: Uuid) -> Result<Option<SkillRow>> {
    sqlx::query(&format!("SELECT {COLUMNS} FROM {FROM} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(skill_from)
        .transpose()
}

/// Applies `patch` to skill `id`, saving the old text when it changes; `edited` marks a user change.
///
/// Switching it on or off clears why it was retired, and switching it back on counts as a use.
async fn patch(
    tx: &mut PgConnection,
    id: Uuid,
    patch: SkillPatch<'_>,
    edited: bool,
) -> Result<Option<SkillRow>> {
    if patch.changes_text() {
        save_version(tx, id).await?;
    }

    let done = sqlx::query(
        "UPDATE skills SET
            name = COALESCE($2, name),
            description = COALESCE($3, description),
            body = COALESCE($4, body),
            uses = CASE WHEN $5 AND NOT enabled THEN uses + 1 ELSE uses END,
            last_used = CASE WHEN $5 AND NOT enabled THEN now() ELSE last_used END,
            retired_at = CASE WHEN $5 IS NULL THEN retired_at END,
            enabled = COALESCE($5, enabled),
            edited = CASE WHEN $6 THEN $7 ELSE edited END,
            updated_at = CASE WHEN $6 THEN now() ELSE updated_at END
         WHERE id = $1",
    )
    .bind(id)
    .bind(patch.name)
    .bind(patch.description)
    .bind(patch.body)
    .bind(patch.enabled)
    .bind(patch.changes_text())
    .bind(edited)
    .execute(&mut *tx)
    .await?;

    if done.rows_affected() == 0 {
        return Ok(None);
    }

    skill_by_id(tx, id).await
}

impl Store {
    /// The user's skills, most recently used first.
    pub(crate) async fn visible_skills(&self, user: &UserKey) -> Result<Vec<SkillRow>> {
        sqlx::query(&format!(
            "SELECT {COLUMNS} FROM {FROM} WHERE {VISIBLE}
             ORDER BY s.last_used DESC NULLS LAST, s.updated_at DESC"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(skill_from)
        .collect()
    }

    /// Adds a learned skill; `None` when the name is taken or at `SKILL_LIMIT`.
    pub async fn create_skill(&self, owner: &UserKey, skill: NewSkill<'_>) -> Result<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM skills
             WHERE user_id = $1",
        )
        .bind(owner.as_ref())
        .fetch_one(&mut *tx)
        .await?;

        if count >= SKILL_LIMIT {
            return Ok(None);
        }

        let id = Uuid::new_v4();
        let added = sqlx::query(
            "INSERT INTO skills (id, user_id, name, description, body, by_user)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(owner.as_ref())
        .bind(skill.name)
        .bind(skill.description)
        .bind(skill.body)
        .bind(skill.by_user)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((added.rows_affected() == 1).then_some(id))
    }

    /// Changes one of the owner's skills on Thingy's behalf.
    pub(crate) async fn learn_skill_change(
        &self,
        owner: &UserKey,
        id: Uuid,
        change: SkillPatch<'_>,
    ) -> Result<Option<SkillRow>> {
        let mut tx = self.pool.begin().await?;
        let owned: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM skills WHERE id = $1 AND user_id = $2)",
        )
        .bind(id)
        .bind(owner.as_ref())
        .fetch_one(&mut *tx)
        .await?;

        if !owned {
            return Ok(None);
        }

        let changed = patch(&mut tx, id, change, false).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// Edits a skill visible to the user; `None` when missing.
    pub(crate) async fn edit_skill(
        &self,
        user: &UserKey,
        id: Uuid,
        change: SkillPatch<'_>,
    ) -> Result<Option<SkillRow>> {
        let mut tx = self.pool.begin().await?;
        let visible: bool = sqlx::query_scalar(&format!(
            "SELECT EXISTS (SELECT 1 FROM skills s WHERE s.id = $2 AND {VISIBLE})"
        ))
        .bind(user.as_ref())
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;

        if !visible {
            return Ok(None);
        }

        let changed = patch(&mut tx, id, change, true).await?;
        tx.commit().await?;
        Ok(changed)
    }

    pub(crate) async fn delete_skill(&self, user: &UserKey, id: Uuid) -> Result<bool> {
        let done = sqlx::query(&format!(
            "DELETE FROM skills s WHERE s.id = $2 AND {VISIBLE}"
        ))
        .bind(user.as_ref())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Restores a visible skill's newest earlier version; `None` when there is none.
    pub(crate) async fn undo_skill(&self, user: &UserKey, id: Uuid) -> Result<Option<SkillRow>> {
        let mut tx = self.pool.begin().await?;
        let restored = sqlx::query(&format!(
            "WITH last AS (
                DELETE FROM skill_versions WHERE skill_id = $2 AND seq =
                    (SELECT MAX(seq) FROM skill_versions WHERE skill_id = $2)
                RETURNING name, description, body, edited)
             UPDATE skills s SET name = last.name, description = last.description,
                body = last.body, edited = last.edited, updated_at = now()
             FROM last WHERE s.id = $2 AND {VISIBLE}"
        ))
        .bind(user.as_ref())
        .bind(id)
        .execute(&mut *tx)
        .await?;

        if restored.rows_affected() == 0 {
            return Ok(None);
        }

        let skill = skill_by_id(&mut tx, id).await?;
        tx.commit().await?;
        Ok(skill)
    }

    /// The owner's enabled skill `name` (case-insensitive), counted as used.
    pub(crate) async fn use_skill(&self, owner: &UserKey, name: &str) -> Result<Option<SkillRow>> {
        let id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE skills SET uses = uses + 1, last_used = now()
             WHERE user_id = $1 AND lower(name) = lower($2) AND enabled RETURNING id",
        )
        .bind(owner.as_ref())
        .bind(name.trim())
        .fetch_optional(&self.pool)
        .await?;
        let Some(id) = id else {
            return Ok(None);
        };
        let mut conn = self.pool.acquire().await?;
        skill_by_id(&mut conn, id).await
    }

    /// Switches off every learned skill nobody loaded for `idle`, counting from when it was made
    /// when it was never used; skills the user asked for or edited stay. Returns how many.
    pub(crate) async fn retire_unused_skills(&self, idle: Duration) -> Result<u64> {
        let done = sqlx::query(
            "UPDATE skills SET enabled = FALSE, retired_at = now()
             WHERE enabled AND NOT edited AND NOT by_user
                AND COALESCE(last_used, created_at) < now() - make_interval(secs => $1)",
        )
        .bind(idle.as_secs_f64())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Counts a turn in `chat` towards its next skill review.
    pub(crate) async fn count_skill_turn(&self, chat: Uuid) -> Result<Review> {
        let row = sqlx::query(
            "INSERT INTO skill_reviews (chat_id, turns) VALUES ($1, 1)
             ON CONFLICT (chat_id) DO UPDATE SET turns = skill_reviews.turns + 1
             RETURNING turns, since",
        )
        .bind(chat)
        .fetch_one(&self.pool)
        .await?;
        Ok(Review {
            turns: row.try_get(0)?,
            since: row.try_get(1)?,
        })
    }

    /// Starts `chat`'s count again from `at`, when a review read up to.
    pub(crate) async fn reviewed_skills(&self, chat: Uuid, at: DateTime<Utc>) -> Result<()> {
        sqlx::query("UPDATE skill_reviews SET turns = 0, since = $2 WHERE chat_id = $1")
            .bind(chat)
            .bind(at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_skills.rs"]
mod tests;
