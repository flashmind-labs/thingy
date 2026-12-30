//! Inbound webhooks configured per user.

use super::Store;
use crate::protocol::{WebhookCall, WebhookCallOutcome, WebhookCalls};
use anyhow::Result;
use chrono::{DateTime, Utc};
use sqlx::Row;
use std::time::SystemTime;
use uuid::Uuid;

/// How many days the calls of a webhook are kept.
const CALL_DAYS: i32 = 7;
/// How many calls one page of the log holds.
const CALLS_PAGE: usize = 50;

/// One configured inbound webhook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub token: String,
    pub secret: Option<String>,
    pub custom_domain: Option<String>,
    pub prompt: Option<String>,
    pub chat_id: Option<String>,
    pub bot_id: Option<String>,
    pub enabled: bool,
    pub last_triggered_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Parameters for creating a webhook.
#[derive(Debug, Clone)]
pub struct NewWebhook<'a> {
    pub name: &'a str,
    pub secret: Option<&'a str>,
    pub custom_domain: Option<&'a str>,
    pub prompt: Option<&'a str>,
    pub chat_id: Option<&'a str>,
    pub bot_id: Option<&'a str>,
}

/// Fields that can be updated on an existing webhook.
#[derive(Debug, Clone, Default)]
pub struct UpdateWebhook<'a> {
    pub name: Option<&'a str>,
    pub secret: Option<Option<&'a str>>,
    pub custom_domain: Option<Option<&'a str>>,
    pub prompt: Option<Option<&'a str>>,
    pub chat_id: Option<Option<&'a str>>,
    pub bot_id: Option<Option<&'a str>>,
    pub enabled: Option<bool>,
}

/// One call of a webhook, to be put in its log.
#[derive(Debug, Clone)]
pub struct NewWebhookCall<'a> {
    pub webhook_id: &'a str,
    pub address: Option<&'a str>,
    /// The caller's `User-Agent`.
    pub agent: Option<&'a str>,
    pub event: Option<&'a str>,
    pub outcome: WebhookCallOutcome,
    pub payload: Option<&'a str>,
}

fn decode_row(row: sqlx::postgres::PgRow) -> Result<WebhookRow> {
    Ok(WebhookRow {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        name: row.try_get("name")?,
        token: row.try_get("token")?,
        secret: row.try_get("secret")?,
        custom_domain: row.try_get("custom_domain")?,
        prompt: row.try_get("prompt")?,
        chat_id: row.try_get("chat_id")?,
        bot_id: row.try_get("bot_id")?,
        enabled: row.try_get("enabled")?,
        last_triggered_at: row.try_get("last_triggered_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn new_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

const SELECT_COLUMNS: &str = "id, user_id, name, token, secret, custom_domain, prompt, chat_id, \
    bot_id, enabled, last_triggered_at, created_at, updated_at";

impl Store {
    /// Creates a new inbound webhook for `user_id` with a fresh unguessable token.
    pub async fn create_webhook(&self, user_id: &str, new: NewWebhook<'_>) -> Result<WebhookRow> {
        let id = Uuid::new_v4().to_string();
        let token = new_token();
        let sql = format!(
            "INSERT INTO webhooks (id, user_id, name, token, secret, custom_domain, prompt, chat_id, bot_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             RETURNING {SELECT_COLUMNS}"
        );
        let row = sqlx::query(&sql)
            .bind(&id)
            .bind(user_id)
            .bind(new.name)
            .bind(&token)
            .bind(new.secret)
            .bind(new.custom_domain)
            .bind(new.prompt)
            .bind(new.chat_id)
            .bind(new.bot_id)
            .fetch_one(&self.pool)
            .await?;

        decode_row(row)
    }

    /// Lists all webhooks belonging to `user_id`, newest first.
    pub async fn list_webhooks(&self, user_id: &str) -> Result<Vec<WebhookRow>> {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM webhooks WHERE user_id = $1 ORDER BY created_at DESC"
        );
        let rows = sqlx::query(&sql)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?;

        rows.into_iter().map(decode_row).collect()
    }

    /// Fetches a single webhook owned by `user_id`.
    pub async fn get_webhook(&self, user_id: &str, id: &str) -> Result<Option<WebhookRow>> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM webhooks WHERE user_id = $1 AND id = $2");
        let row = sqlx::query(&sql)
            .bind(user_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        row.map(decode_row).transpose()
    }

    /// Looks up a webhook by its public delivery token.
    pub async fn get_webhook_by_token(&self, token: &str) -> Result<Option<WebhookRow>> {
        let sql = format!("SELECT {SELECT_COLUMNS} FROM webhooks WHERE token = $1");
        let row = sqlx::query(&sql)
            .bind(token)
            .fetch_optional(&self.pool)
            .await?;

        row.map(decode_row).transpose()
    }

    /// Updates mutable fields on a webhook owned by `user_id`.
    pub async fn update_webhook(
        &self,
        user_id: &str,
        id: &str,
        patch: UpdateWebhook<'_>,
    ) -> Result<Option<WebhookRow>> {
        let Some(existing) = self.get_webhook(user_id, id).await? else {
            return Ok(None);
        };

        let name = patch.name.unwrap_or(&existing.name);
        let secret = patch.secret.unwrap_or(existing.secret.as_deref());
        let custom_domain = patch
            .custom_domain
            .unwrap_or(existing.custom_domain.as_deref());
        let prompt = patch.prompt.unwrap_or(existing.prompt.as_deref());
        let chat_id = patch.chat_id.unwrap_or(existing.chat_id.as_deref());
        let bot_id = patch.bot_id.unwrap_or(existing.bot_id.as_deref());
        let enabled = patch.enabled.unwrap_or(existing.enabled);

        let sql = format!(
            "UPDATE webhooks \
             SET name = $3, secret = $4, custom_domain = $5, prompt = $6, chat_id = $7, \
                 bot_id = $8, enabled = $9, updated_at = NOW() \
             WHERE user_id = $1 AND id = $2 \
             RETURNING {SELECT_COLUMNS}"
        );
        let row = sqlx::query(&sql)
            .bind(user_id)
            .bind(id)
            .bind(name)
            .bind(secret)
            .bind(custom_domain)
            .bind(prompt)
            .bind(chat_id)
            .bind(bot_id)
            .bind(enabled)
            .fetch_optional(&self.pool)
            .await?;

        row.map(decode_row).transpose()
    }

    /// Deletes a webhook owned by `user_id`. Returns whether a row was removed.
    pub async fn delete_webhook(&self, user_id: &str, id: &str) -> Result<bool> {
        let result = sqlx::query("DELETE FROM webhooks WHERE user_id = $1 AND id = $2")
            .bind(user_id)
            .bind(id)
            .execute(&self.pool)
            .await?;

        Ok(result.rows_affected() > 0)
    }

    /// Records the latest delivery timestamp for a webhook.
    pub async fn touch_webhook_triggered(&self, id: &str) -> Result<()> {
        sqlx::query("UPDATE webhooks SET last_triggered_at = NOW() WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    /// Puts a call in its webhook's log.
    pub async fn add_webhook_call(&self, call: NewWebhookCall<'_>) -> Result<()> {
        sqlx::query(
            "INSERT INTO webhook_calls (webhook_id, address, agent, event, outcome, payload)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(call.webhook_id)
        .bind(call.address)
        .bind(call.agent)
        .bind(call.event)
        .bind(<&str>::from(call.outcome))
        .bind(call.payload)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// One page of the log of a webhook owned by `user_id`, newest first, of the calls older
    /// than call `before`. `None` when the user has no such webhook.
    pub async fn webhook_calls(
        &self,
        user_id: &str,
        webhook_id: &str,
        before: Option<i64>,
    ) -> Result<Option<WebhookCalls>> {
        if self.get_webhook(user_id, webhook_id).await?.is_none() {
            return Ok(None);
        }

        let rows = sqlx::query(
            "SELECT id, at, address, agent, event, outcome, payload FROM webhook_calls
             WHERE webhook_id = $1 AND ($2::bigint IS NULL OR id < $2)
               AND at > now() - make_interval(days => $3)
             ORDER BY id DESC LIMIT $4",
        )
        .bind(webhook_id)
        .bind(before)
        .bind(CALL_DAYS)
        // One more than a page tells whether there are older calls.
        .bind(i64::try_from(CALLS_PAGE + 1)?)
        .fetch_all(&self.pool)
        .await?;

        let more = rows.len() > CALLS_PAGE;
        let calls = rows
            .into_iter()
            .take(CALLS_PAGE)
            .map(|row| {
                Ok(WebhookCall {
                    id: row.try_get("id")?,
                    at: SystemTime::from(row.try_get::<DateTime<Utc>, _>("at")?),
                    address: row.try_get("address")?,
                    agent: row.try_get("agent")?,
                    event: row.try_get("event")?,
                    outcome: row.try_get::<&str, _>("outcome")?.parse()?,
                    payload: row.try_get("payload")?,
                })
            })
            .collect::<Result<_>>()?;

        Ok(Some(WebhookCalls { calls, more }))
    }

    /// Deletes the calls older than `CALL_DAYS` from the logs of all webhooks.
    pub async fn purge_webhook_calls(&self) -> Result<u64> {
        let purged =
            sqlx::query("DELETE FROM webhook_calls WHERE at <= now() - make_interval(days => $1)")
                .bind(CALL_DAYS)
                .execute(&self.pool)
                .await?;

        Ok(purged.rows_affected())
    }
}
