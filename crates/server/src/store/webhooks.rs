//! Inbound webhooks configured per user.

use super::{
    Store,
    chats::{SessionChat, ensure_session},
    pg_text,
    sessions::surface_chat,
    updates::{Readers, UpdateOp, log_chat, log_messages},
};
use crate::protocol::{WebhookCall, WebhookCallOutcome, WebhookCalls, WebhookPost};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use flashmind::core::Conversation;
use sqlx::{PgConnection, Row};
use std::time::SystemTime;
use uuid::Uuid;

/// A call as it was posted to a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostedCall {
    pub chat: Uuid,
}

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
    pub bot_id: Option<String>,
    /// `None` when Thingy reads each call.
    pub post: Option<WebhookPost>,
    /// The chat of `WebhookPost::SameChat`.
    pub chat_id: Option<Uuid>,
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
    pub bot_id: Option<&'a str>,
    pub post: Option<WebhookPost>,
    pub chat_id: Option<Uuid>,
}

/// Fields that can be updated on an existing webhook.
#[derive(Debug, Clone, Default)]
pub struct UpdateWebhook<'a> {
    pub name: Option<&'a str>,
    pub secret: Option<Option<&'a str>>,
    pub custom_domain: Option<Option<&'a str>>,
    pub prompt: Option<Option<&'a str>>,
    pub bot_id: Option<Option<&'a str>>,
    /// The mode and its chat change together.
    pub post: Option<(Option<WebhookPost>, Option<Uuid>)>,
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
        bot_id: row.try_get("bot_id")?,
        post: row
            .try_get::<Option<&str>, _>("post")?
            .map(str::parse)
            .transpose()?,
        chat_id: row.try_get("chat_id")?,
        enabled: row.try_get("enabled")?,
        last_triggered_at: row.try_get("last_triggered_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn new_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

const SELECT_COLUMNS: &str = "id, user_id, name, token, secret, custom_domain, prompt, \
    bot_id, post, chat_id, enabled, last_triggered_at, created_at, updated_at";

impl Store {
    /// Creates a new inbound webhook for `user_id` with a fresh unguessable token.
    pub async fn create_webhook(&self, user_id: &str, new: NewWebhook<'_>) -> Result<WebhookRow> {
        let id = Uuid::new_v4().to_string();
        let token = new_token();
        let sql = format!(
            "INSERT INTO webhooks (id, user_id, name, token, secret, custom_domain, prompt, bot_id, \
             post, chat_id) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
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
            .bind(new.bot_id)
            .bind(new.post.map(<&str>::from))
            .bind(new.chat_id)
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
        let bot_id = patch.bot_id.unwrap_or(existing.bot_id.as_deref());
        let enabled = patch.enabled.unwrap_or(existing.enabled);
        let (post, chat_id) = patch.post.unwrap_or((existing.post, existing.chat_id));

        let sql = format!(
            "UPDATE webhooks \
             SET name = $3, secret = $4, custom_domain = $5, prompt = $6, \
                 bot_id = $7, enabled = $8, post = $9, chat_id = $10, updated_at = NOW() \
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
            .bind(bot_id)
            .bind(enabled)
            .bind(post.map(<&str>::from))
            .bind(chat_id)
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

    /// Makes an empty chat titled `title` for the calls of a webhook.
    pub(crate) async fn create_webhook_chat(&self, user: &str, title: &str) -> Result<Uuid> {
        let mut tx = self.pool.begin().await?;
        let chat = new_chat(&mut tx, user, title).await?;
        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::Members).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(chat)
    }

    /// Posts `text` to the chat of `webhook`, with no run. The chat is a new one for
    /// `NewChat`, and in place of a deleted one for `SameChat`. `None` when delivery
    /// `delivery_id` was posted before.
    pub(crate) async fn post_webhook_call(
        &self,
        user: &str,
        webhook: &str,
        delivery_id: &str,
        signed: bool,
        text: &str,
    ) -> Result<Option<PostedCall>> {
        let mut tx = self.pool.begin().await?;
        let first = sqlx::query(
            "INSERT INTO webhook_posts (webhook_id, delivery_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(webhook)
        .bind(delivery_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if first == 0 {
            return Ok(None);
        }

        // Locked, so two calls at once do not each make the chat.
        let row = sqlx::query(
            "SELECT name, post, chat_id FROM webhooks WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(webhook)
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        let name: String = row.try_get("name")?;
        let same = row.try_get::<Option<&str>, _>("post")? == Some(WebhookPost::SameChat.into());
        let kept: Option<Uuid> = sqlx::query_scalar(
            "SELECT c.id FROM chats c JOIN chat_members m ON m.chat_id = c.id
             WHERE c.id = $1 AND m.user_id = $2 AND c.kind = 'session' FOR UPDATE OF c",
        )
        .bind(row.try_get::<Option<Uuid>, _>("chat_id")?.filter(|_| same))
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?;

        let mut bumped = Vec::new();
        let chat = match kept {
            Some(chat) => chat,
            None => {
                let chat = new_chat(&mut tx, user, &name).await?;

                if same {
                    sqlx::query("UPDATE webhooks SET chat_id = $2 WHERE id = $1")
                        .bind(webhook)
                        .bind(chat)
                        .execute(&mut *tx)
                        .await?;
                }

                bumped.extend(log_chat(&mut tx, chat, UpdateOp::Chat, Readers::Members).await?);
                chat
            }
        };

        bumped.extend(surface_chat(&mut tx, chat, user).await?);

        // A line naming the webhook opens the turn, as for a routine. The text is kept as
        // `copied`: someone outside wrote it, so memory learns nothing from it. Apps draw
        // it with nothing live unless its call was signed.
        let opener: i64 = sqlx::query_scalar(
            "WITH next AS (SELECT nextval(pg_get_serial_sequence('messages', 'id')) AS id)
             INSERT INTO messages (id, chat_id, role, turn_id, content, sent_at)
             SELECT id, $1, 'scheduled', id, $2, now() FROM next RETURNING id",
        )
        .bind(chat)
        .bind(pg_text(&name))
        .fetch_one(&mut *tx)
        .await?;
        let message: i64 = sqlx::query_scalar(
            "INSERT INTO messages (chat_id, role, turn_id, content, sent_at, copied, post_signed)
             VALUES ($1, 'assistant', $2, $3, now(), TRUE, $4) RETURNING id",
        )
        .bind(chat)
        .bind(opener)
        .bind(pg_text(text))
        .bind(signed)
        .fetch_one(&mut *tx)
        .await?;

        // A titled chat stays titled, so no model is asked for a title again.
        sqlx::query(
            "UPDATE chats SET updated_at = now(),
                 titled_at = CASE WHEN titled_at >= updated_at THEN now() ELSE titled_at END
             WHERE id = $1",
        )
        .bind(chat)
        .execute(&mut *tx)
        .await?;
        bumped.extend(
            log_messages(
                &mut tx,
                chat,
                &[opener, message],
                UpdateOp::Message,
                Readers::Members,
            )
            .await?,
        );
        tx.commit().await?;
        self.announce(&bumped);

        Ok(Some(PostedCall { chat }))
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
        sqlx::query("DELETE FROM webhook_posts WHERE at <= now() - make_interval(days => $1)")
            .bind(CALL_DAYS)
            .execute(&self.pool)
            .await?;

        Ok(purged.rows_affected())
    }
}

/// An empty chat of `user`, listed, with a title that stays.
async fn new_chat(tx: &mut PgConnection, user: &str, title: &str) -> Result<Uuid> {
    let chat = Uuid::new_v4();

    if ensure_session(tx, user, chat).await? != SessionChat::New {
        bail!("a fresh chat id was already taken");
    }

    sqlx::query(
        "UPDATE chats SET title = $2, titled_at = now(), title_settled = TRUE WHERE id = $1",
    )
    .bind(chat)
    .bind(pg_text(title))
    .execute(&mut *tx)
    .await?;
    // A chat is listed once it has its session.
    sqlx::query("INSERT INTO sessions (chat_id, context) VALUES ($1, $2)")
        .bind(chat)
        .bind(serde_json::to_string(&Conversation::new())?)
        .execute(&mut *tx)
        .await?;

    Ok(chat)
}
