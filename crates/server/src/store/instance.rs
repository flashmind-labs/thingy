//! The owner of a single-user instance, kept in `server_settings` so the first claim wins,
//! and the models the owner picked.

use super::{
    Store,
    user_keys::{insert_account, new_account},
};
use crate::{app::TurnKind, store::SignIn};
use anyhow::Result;
use iroh::EndpointId;
use serde_json::Value;
use uuid::Uuid;

/// The `server_settings` key that holds the owner's account id.
const OWNER: &str = "owner";

/// The `server_settings` key that holds the owner's model for jobs of `kind`.
fn model_key(kind: TurnKind) -> &'static str {
    match kind {
        TurnKind::Chat => "chat_model",
        TurnKind::Voice => "voice_model",
        TurnKind::Background => "background_model",
        TurnKind::SubAgents => "sub_agents_model",
        TurnKind::Routines => "routines_model",
        TurnKind::EventTriage => "event_triage_model",
        TurnKind::SkillReviewer => "skill_reviewer_model",
        TurnKind::ImprovementReviewer => "improvement_reviewer_model",
        TurnKind::Helpers => "helpers_model",
    }
}

impl Store {
    /// The account that owns the instance, once one claimed it.
    pub async fn instance_owner(&self) -> Result<Option<String>> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(OWNER)
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.and_then(|value| value.as_str().map(str::to_owned)))
    }

    /// Makes `user` the owner, claimed by key `by`; false when already claimed.
    pub async fn claim_instance(&self, user: &str, by: &EndpointId) -> Result<bool> {
        let claimed = sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
        )
        .bind(OWNER)
        .bind(Value::String(user.to_owned()))
        .bind(by.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(claimed > 0)
    }

    /// Makes a new account for `endpoint` and the owner, atomically; `None` if owned or the key already has an account.
    pub async fn claim_instance_new(&self, endpoint: &EndpointId) -> Result<Option<SignIn>> {
        let user = Uuid::new_v4().simple().to_string();
        let mut tx = self.pool.begin().await?;
        // Claimed first: a second claim waits on this row and then finds it.
        let claimed = sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
        )
        .bind(OWNER)
        .bind(Value::String(user.clone()))
        .bind(endpoint.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if claimed == 0 || !insert_account(&mut tx, &user, endpoint).await? {
            tx.rollback().await?;
            return Ok(None);
        }

        tx.commit().await?;
        Ok(Some(new_account(&user)))
    }

    /// The model the owner picked for turns of `kind`, as `provider:model`.
    pub(crate) async fn owner_model(&self, kind: TurnKind) -> Result<Option<String>> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(model_key(kind))
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.and_then(|value| value.as_str().map(str::to_owned)))
    }

    /// Picks `model` for turns of `kind`, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_owner_model(
        &self,
        kind: TurnKind,
        model: Option<&str>,
        by: &str,
    ) -> Result<()> {
        let Some(model) = model else {
            sqlx::query("DELETE FROM server_settings WHERE key = $1")
                .bind(model_key(kind))
                .execute(&self.pool)
                .await?;
            return Ok(());
        };

        sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE
             SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(model_key(kind))
        .bind(Value::String(model.to_owned()))
        .bind(by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_instance.rs"]
mod tests;
