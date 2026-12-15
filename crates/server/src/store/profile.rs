//! State and notes of the one-time profile pass (see `crate::memory::profile`).

use super::Store;
use crate::account::user::UserKey;
use anyhow::Result;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::Row;

/// One thing the profile pass noticed about the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileNote {
    /// The day of the email or event it came from, when it has one.
    pub date: Option<NaiveDate>,
    pub text: String,
}

/// How far the read of one source got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileRead {
    /// Mail before this is still to read; `None` before the first year.
    pub read_before: Option<DateTime<Utc>>,
    pub finished: bool,
    /// When a read of it last started; `None` before the first.
    pub attempted_at: Option<DateTime<Utc>>,
}

/// A saved note that is not condensed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNote {
    pub id: i64,
    pub note: ProfileNote,
}

impl Store {
    pub(crate) async fn profile_read(&self, user: &UserKey, source: &str) -> Result<ProfileRead> {
        let row = sqlx::query(
            "SELECT read_before, finished_at, attempted_at FROM profile_reads
             WHERE user_id=$1 AND source=$2",
        )
        .bind(user.as_ref())
        .bind(source)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(ProfileRead::default());
        };
        let finished: Option<DateTime<Utc>> = row.try_get("finished_at")?;
        Ok(ProfileRead {
            read_before: row.try_get("read_before")?,
            finished: finished.is_some(),
            attempted_at: row.try_get("attempted_at")?,
        })
    }

    /// Saves `notes` and moves the read of `source` back to `read_before`, together.
    pub(crate) async fn add_profile_notes(
        &self,
        user: &UserKey,
        source: &str,
        notes: &[ProfileNote],
        read_before: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let dates: Vec<Option<NaiveDate>> = notes.iter().map(|note| note.date).collect();
        let texts: Vec<&str> = notes.iter().map(|note| note.text.as_str()).collect();
        sqlx::query(
            "INSERT INTO profile_notes (user_id, source, noted_on, note)
             SELECT $1, $2, * FROM UNNEST($3::date[], $4::text[])",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(&dates)
        .bind(&texts)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, read_before) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, source) DO UPDATE SET read_before=excluded.read_before",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(read_before)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Notes that a read of `source` starts now.
    pub(crate) async fn start_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, attempted_at) VALUES ($1, $2, now())
             ON CONFLICT (user_id, source) DO UPDATE SET attempted_at=now()",
        )
        .bind(user.as_ref())
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn finish_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, finished_at) VALUES ($1, $2, now())
             ON CONFLICT (user_id, source) DO UPDATE SET finished_at=now()",
        )
        .bind(user.as_ref())
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets the read of `source` and its notes, so the next read starts over.
    pub(crate) async fn reset_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;

        for table in ["profile_notes", "profile_reads"] {
            sqlx::query(&format!(
                "DELETE FROM {table} WHERE user_id=$1 AND source=$2"
            ))
            .bind(user.as_ref())
            .bind(source)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// The notes about the user not condensed yet, undated ones first, then oldest first.
    pub(crate) async fn profile_notes(&self, user: &UserKey) -> Result<Vec<StoredNote>> {
        let rows = sqlx::query(
            "SELECT id, noted_on, note FROM profile_notes
             WHERE user_id=$1 AND condensed_at IS NULL
             ORDER BY noted_on NULLS FIRST, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(StoredNote {
                    id: row.try_get("id")?,
                    note: ProfileNote {
                        date: row.try_get("noted_on")?,
                        text: row.try_get("note")?,
                    },
                })
            })
            .collect()
    }

    /// Marks the notes `ids` condensed, so the next condensing leaves them out.
    pub(crate) async fn condensed_profile_notes(&self, user: &UserKey, ids: &[i64]) -> Result<()> {
        sqlx::query(
            "UPDATE profile_notes SET condensed_at=now() WHERE user_id=$1 AND id = ANY($2)",
        )
        .bind(user.as_ref())
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_profile.rs"]
mod tests;
