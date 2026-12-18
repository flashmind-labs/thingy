//! Approval cards an older server saved, brought up to date at start: labels read as the
//! server writes them now, and each email an item is opens in the apps.

use super::{
    chats::touch,
    updates::{Readers, UpdateOp, log_messages},
};
use crate::{apps::permissions, protocol::ApprovalField};
use anyhow::Result;
use flashmind::core::Conversation;
use sqlx::{PgPool, Row};
use uuid::Uuid;

/// Refreshes every saved card with an old label or with items but no email, and logs each
/// card it changed, so the apps fetch it again.
pub(super) async fn run(pool: &PgPool) -> Result<()> {
    let cards = sqlx::query(
        "SELECT a.message_id, a.query_id, m.chat_id FROM approvals a
         JOIN messages m ON m.id = a.message_id
         WHERE EXISTS (SELECT 1 FROM approval_fields f WHERE f.message_id = a.message_id
                       AND (f.label LIKE '% id' OR f.label LIKE '% ids'))
            OR (EXISTS (SELECT 1 FROM approval_fields f
                        WHERE f.message_id = a.message_id AND f.item IS NOT NULL)
                AND NOT EXISTS (SELECT 1 FROM approval_fields f
                                WHERE f.message_id = a.message_id AND f.email IS NOT NULL))",
    )
    .fetch_all(pool)
    .await?;
    let mut refreshed = 0;

    for card in cards {
        let message: i64 = card.try_get(0)?;
        let query_id: String = card.try_get(1)?;
        let chat: Uuid = card.try_get(2)?;

        // One card that cannot be refreshed leaves the others to be.
        match refresh(pool, message, &query_id, chat).await {
            Ok(true) => refreshed += 1,
            Ok(false) => {}
            Err(error) => log::warn!("refreshing saved card {message}: {error:#}"),
        }
    }

    if refreshed > 0 {
        log::info!("refreshed {refreshed} saved approval card(s)");
    }

    Ok(())
}

/// Brings the card `message` up to date from its chat's context; whether it changed.
async fn refresh(pool: &PgPool, message: i64, query_id: &str, chat: Uuid) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let context: Option<String> =
        sqlx::query_scalar("SELECT context FROM sessions WHERE chat_id = $1")
            .bind(chat)
            .fetch_optional(&mut *tx)
            .await?;
    let conversation: Conversation = match context.as_deref().map(serde_json::from_str) {
        Some(Ok(conversation)) => conversation,
        Some(Err(error)) => {
            log::warn!("saved card {message}: unreadable context: {error}");
            return Ok(false);
        }
        None => Conversation::new(),
    };

    let rows = sqlx::query(
        "SELECT position, label, value, item, email::text FROM approval_fields
         WHERE message_id = $1 ORDER BY position FOR UPDATE",
    )
    .bind(message)
    .fetch_all(&mut *tx)
    .await?;
    let mut positions = Vec::with_capacity(rows.len());
    let mut fields = Vec::with_capacity(rows.len());

    for row in rows {
        positions.push(row.try_get::<i32, _>(0)?);
        fields.push(ApprovalField {
            label: row.try_get(1)?,
            value: row.try_get(2)?,
            item: row
                .try_get::<Option<i32>, _>(3)?
                .and_then(|item| u32::try_from(item).ok()),
            email: row
                .try_get::<Option<String>, _>(4)?
                .and_then(|email| serde_json::from_str(&email).ok()),
        });
    }

    if !permissions::refresh_saved(&mut fields, query_id, &conversation) {
        return Ok(false);
    }

    let labels: Vec<&str> = fields.iter().map(|field| field.label.as_str()).collect();
    let emails: Vec<Option<String>> = fields
        .iter()
        .map(|field| {
            field
                .email
                .as_ref()
                .and_then(|email| serde_json::to_string(email).ok())
        })
        .collect();
    sqlx::query(
        "UPDATE approval_fields SET label = f.label, email = f.email::jsonb
         FROM unnest($2::int[], $3::text[], $4::text[]) f (position, label, email)
         WHERE approval_fields.message_id = $1 AND approval_fields.position = f.position",
    )
    .bind(message)
    .bind(&positions)
    .bind(&labels)
    .bind(&emails)
    .execute(&mut *tx)
    .await?;
    // A device holding the old card fetches it again.
    touch(&mut tx, chat).await?;
    log_messages(
        &mut tx,
        chat,
        &[message],
        UpdateOp::Message,
        Readers::Members,
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
#[path = "../tests/store_saved_cards.rs"]
mod tests;
