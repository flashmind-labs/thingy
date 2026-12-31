//! The phone's last position, the user's timezone, the languages they speak
//! and when their chats compact.

use super::Store;
use crate::{account::user::UserKey, protocol::CompactionSettings};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};

/// The phone's last reported position.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    /// Radius in meters.
    pub accuracy: f64,
    pub timezone: String,
    /// Reverse-geocoded name, such as "Shinjuku, Tokyo, Japan".
    pub place: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl Store {
    /// Saves the phone's location and the timezone it was in.
    pub(crate) async fn update_location(&self, user: &UserKey, fix: &Location) -> Result<()> {
        sqlx::query(
            "INSERT INTO locations (user_id, latitude, longitude, accuracy, timezone, place, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (user_id) DO UPDATE SET latitude=excluded.latitude,
                 longitude=excluded.longitude, accuracy=excluded.accuracy,
                 timezone=excluded.timezone, place=excluded.place, updated_at=excluded.updated_at",
        )
        .bind(user.as_ref())
        .bind(fix.latitude)
        .bind(fix.longitude)
        .bind(fix.accuracy)
        .bind(&fix.timezone)
        .bind(&fix.place)
        .bind(fix.updated_at)
        .execute(&self.pool)
        .await?;
        self.set_timezone(user, &fix.timezone).await
    }

    /// Saves the user's timezone; a change reloads the scheduler since jobs run in local time.
    pub(crate) async fn set_timezone(&self, user: &UserKey, timezone: &str) -> Result<()> {
        let changed = sqlx::query(
            "UPDATE users SET timezone=$2 WHERE id=$1 AND timezone IS DISTINCT FROM $2",
        )
        .bind(user.as_ref())
        .bind(timezone)
        .execute(&self.pool)
        .await?
        .rows_affected()
            > 0;
        if changed {
            self.notify_crons_changed();
        }

        Ok(())
    }

    pub(crate) async fn get_location(&self, user: &UserKey) -> Result<Option<Location>> {
        let row = sqlx::query(
            "SELECT latitude, longitude, accuracy, timezone, place, updated_at FROM locations
             WHERE user_id=$1",
        )
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(Location {
                latitude: r.try_get(0)?,
                longitude: r.try_get(1)?,
                accuracy: r.try_get(2)?,
                timezone: r.try_get(3)?,
                place: r.try_get(4)?,
                updated_at: r.try_get(5)?,
            })
        })
        .transpose()
    }

    pub(crate) async fn delete_location(&self, user: &UserKey) -> Result<()> {
        sqlx::query("DELETE FROM locations WHERE user_id=$1")
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub(crate) async fn get_timezone(&self, user: &UserKey) -> Result<String> {
        Ok(self
            .saved_timezone(user)
            .await?
            .unwrap_or_else(|| "UTC".into()))
    }

    /// The user's explicitly saved timezone, or `None` when none has been recorded yet.
    pub(crate) async fn saved_timezone(&self, user: &UserKey) -> Result<Option<String>> {
        let timezone: Option<String> = sqlx::query_scalar("SELECT timezone FROM users WHERE id=$1")
            .bind(user.as_ref())
            .fetch_optional(&self.pool)
            .await?
            .flatten();
        Ok(timezone)
    }

    /// The language codes the user picked to speak to Thingy, first one
    /// first; empty for automatic or an unknown user.
    pub(crate) async fn speaking_languages(&self, user: &UserKey) -> Result<Vec<String>> {
        let codes: Option<Vec<String>> =
            sqlx::query_scalar("SELECT speaking_languages FROM users WHERE id=$1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?;
        Ok(codes.unwrap_or_default())
    }

    /// Saves the language codes the user speaks to Thingy; empty for automatic.
    pub(crate) async fn set_speaking_languages(
        &self,
        user: &UserKey,
        codes: &[&str],
    ) -> Result<()> {
        sqlx::query("UPDATE users SET speaking_languages=$2 WHERE id=$1")
            .bind(user.as_ref())
            .bind(codes)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// What `user` wrote for the assistant; empty for none or an unknown user.
    pub(crate) async fn custom_instructions(&self, user: &UserKey) -> Result<String> {
        let text: Option<String> =
            sqlx::query_scalar("SELECT custom_instructions FROM users WHERE id=$1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?;
        Ok(text.unwrap_or_default())
    }

    /// Saves what `user` wrote for the assistant; empty for none.
    pub(crate) async fn set_custom_instructions(&self, user: &UserKey, text: &str) -> Result<()> {
        sqlx::query("UPDATE users SET custom_instructions=$2 WHERE id=$1")
            .bind(user.as_ref())
            .bind(text)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// When `user`'s chats compact on their own; the defaults for an unknown user.
    pub(crate) async fn compaction_settings(&self, user: &str) -> Result<CompactionSettings> {
        let row =
            sqlx::query("SELECT auto_compact, compact_percent, compact_cap FROM users WHERE id=$1")
                .bind(user)
                .fetch_optional(&self.pool)
                .await?;
        row.map_or_else(
            || Ok(crate::agent::compaction::DEFAULTS),
            |row| compaction_settings(&row, 0),
        )
    }

    /// Saves when the user's chats compact on their own.
    pub(crate) async fn set_compaction_settings(
        &self,
        user: &UserKey,
        settings: &CompactionSettings,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE users SET auto_compact=$2, compact_percent=$3, compact_cap=$4 WHERE id=$1",
        )
        .bind(user.as_ref())
        .bind(settings.enabled)
        .bind(i16::from(settings.percent))
        .bind(i32::try_from(settings.cap_tokens)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// How closely a memory must match before automatic recall includes it for `user`.
    pub(crate) async fn recall_sensitivity(
        &self,
        user: &UserKey,
    ) -> Result<crate::protocol::RecallSensitivity> {
        let value: Option<String> =
            sqlx::query_scalar("SELECT recall_sensitivity FROM users WHERE id=$1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?;
        Ok(value
            .and_then(|text| text.parse().ok())
            .filter(|level| *level != crate::protocol::RecallSensitivity::Unknown)
            .unwrap_or_default())
    }

    /// Saves how closely a memory must match before automatic recall includes it.
    pub(crate) async fn set_recall_sensitivity(
        &self,
        user: &UserKey,
        sensitivity: crate::protocol::RecallSensitivity,
    ) -> Result<()> {
        sqlx::query("UPDATE users SET recall_sensitivity=$2 WHERE id=$1")
            .bind(user.as_ref())
            .bind(sensitivity.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// The compaction settings in `row`'s three columns from `first` on:
/// `auto_compact`, `compact_percent`, `compact_cap`.
pub(super) fn compaction_settings(row: &PgRow, first: usize) -> Result<CompactionSettings> {
    let percent: i16 = row.try_get(first + 1)?;
    let cap: i32 = row.try_get(first + 2)?;
    Ok(CompactionSettings {
        enabled: row.try_get(first)?,
        percent: u8::try_from(percent)?,
        cap_tokens: u32::try_from(cap)?,
    })
}
