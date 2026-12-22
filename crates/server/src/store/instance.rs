//! The owner of a single-user instance, kept in `server_settings` so the first claim wins,
//! and the models the owner picked.

use super::{
    Store,
    user_keys::{insert_account, new_account},
};
use crate::{app::TurnKind, protocol::ReasoningLevel, store::SignIn};
use anyhow::Result;
use iroh::EndpointId;
use serde_json::Value;
use uuid::Uuid;

/// The `server_settings` key that holds the owner's account id.
const OWNER: &str = "owner";
/// The `server_settings` key that holds the server's configured public base URL.
const PUBLIC_URL: &str = "public_url";
/// The `server_settings` key that holds the owner's picked decision model id.
const DECISION_MODEL: &str = "decision_model";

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

/// The `server_settings` key that holds the owner's thinking level for jobs of `kind`.
fn thinking_key(kind: TurnKind) -> &'static str {
    match kind {
        TurnKind::Chat => "chat_thinking",
        TurnKind::Voice => "voice_thinking",
        TurnKind::Background => "background_thinking",
        TurnKind::SubAgents => "sub_agents_thinking",
        TurnKind::Routines => "routines_thinking",
        TurnKind::EventTriage => "event_triage_thinking",
        TurnKind::SkillReviewer => "skill_reviewer_thinking",
        TurnKind::ImprovementReviewer => "improvement_reviewer_thinking",
        TurnKind::Helpers => "helpers_thinking",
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
        self.owner_setting(model_key(kind)).await
    }

    /// Picks `model` for turns of `kind`, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_owner_model(
        &self,
        kind: TurnKind,
        model: Option<&str>,
        by: &str,
    ) -> Result<()> {
        self.set_owner_setting(model_key(kind), model, by).await
    }

    /// The thinking level the owner picked for jobs of `kind`. One the server no
    /// longer knows is ignored.
    pub(crate) async fn owner_thinking(&self, kind: TurnKind) -> Result<Option<ReasoningLevel>> {
        let saved = self.owner_setting(thinking_key(kind)).await?;
        Ok(saved.and_then(|level| level.parse().ok()))
    }

    /// Picks how long jobs of `kind` think, by account `by`; `None` forgets the pick.
    pub(crate) async fn set_owner_thinking(
        &self,
        kind: TurnKind,
        thinking: Option<ReasoningLevel>,
        by: &str,
    ) -> Result<()> {
        let level = thinking.map(|level| level.to_string());
        self.set_owner_setting(thinking_key(kind), level.as_deref(), by)
            .await
    }

    /// The server's saved public base URL / custom domain, overriding `config.toml`.
    pub(crate) async fn public_url(&self) -> Result<Option<String>> {
        self.owner_setting(PUBLIC_URL).await
    }

    /// Saves the server's public base URL / custom domain, by account `by`; `None` clears it.
    pub(crate) async fn set_public_url(&self, url: Option<&str>, by: &str) -> Result<()> {
        self.set_owner_setting(PUBLIC_URL, url, by).await
    }

    /// The decision model the owner picked, as an OpenRouter decision model id.
    pub(crate) async fn decision_model(&self) -> Result<Option<String>> {
        self.owner_setting(DECISION_MODEL).await
    }

    /// Picks `model` for decision calls, by account `by`; `None` restores the server default.
    pub(crate) async fn set_decision_model(&self, model: Option<&str>, by: &str) -> Result<()> {
        self.set_owner_setting(DECISION_MODEL, model, by).await
    }

    /// The text the owner saved under `key`.
    async fn owner_setting(&self, key: &str) -> Result<Option<String>> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.and_then(|value| value.as_str().map(str::to_owned)))
    }

    /// Saves `value` under `key`, by account `by`; `None` forgets it.
    async fn set_owner_setting(&self, key: &str, value: Option<&str>, by: &str) -> Result<()> {
        let Some(value) = value else {
            sqlx::query("DELETE FROM server_settings WHERE key = $1")
                .bind(key)
                .execute(&self.pool)
                .await?;
            return Ok(());
        };

        sqlx::query(
            "INSERT INTO server_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE
             SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(key)
        .bind(Value::String(value.to_owned()))
        .bind(by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_instance.rs"]
mod tests;
