//! Chats made from a copy that another person sent. Their messages show like any
//! others, but are marked `copied`: they are no turns of the assistant, and what
//! the model reads of them is one quoted entry.

use super::{
    Store,
    messages::{Role, StoredMessage},
    pg_text,
    updates::{Bumped, Readers, UpdateOp, log_chat, log_messages},
};
use crate::{
    account::user::UserKey,
    agent::shared_chat::{Copied, MARK, is_quote, is_too_long_to_quote, quote},
    memory::memories::keeper::mark_after,
    protocol::{Run, SharedCopy, Speaker},
    routines::history::outlives_turns,
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use flashmind::core::{Conversation, ConversationEntry};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

impl Store {
    /// Who sent the copy that `chat` began as; `None` when it is not one.
    pub(crate) async fn shared_from(&self, chat: Uuid) -> Result<Option<String>> {
        let from: Option<Option<String>> =
            sqlx::query_scalar("SELECT shared_from FROM chats WHERE id = $1")
                .bind(chat)
                .fetch_optional(&self.pool)
                .await?;
        Ok(from.flatten())
    }

    /// Notes that a tool gave `run` copied text. Nothing takes this back, and a run
    /// that carries `run` on starts with it.
    pub(crate) async fn note_read_shared(&self, run: &Run) -> Result<()> {
        sqlx::query("UPDATE runs SET read_shared = TRUE WHERE id = $1")
            .bind(&run.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Whether copied text can speak through `run`: a tool gave it some, or an earlier run did
    /// that it goes on from.
    pub(crate) async fn has_read_shared(&self, run: &Run) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT read_shared FROM runs WHERE id = $1")
                .bind(&run.id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Whether the reply of `run`, which starts now in `chat`, can hold copied text.
    pub(crate) async fn can_repeat_shared(
        &self,
        user: &UserKey,
        run: &Run,
        chat: Uuid,
    ) -> Result<bool> {
        // The context is long, so it is read only when it can matter.
        if !can_repeat(&mut *self.pool.acquire().await?, run, chat, true).await? {
            return Ok(false);
        }

        let context = self.context(user, chat).await?;
        let outlives = context.is_some_and(|context| outlives_turns(&context.conversation));
        can_repeat(&mut *self.pool.acquire().await?, run, chat, outlives).await
    }

    /// Notes that `run` works on text from outside. A run that answers its card does too.
    pub(crate) async fn note_untrusted(&self, run: &Run) -> Result<()> {
        sqlx::query("UPDATE runs SET untrusted = TRUE WHERE id = $1 AND NOT untrusted")
            .bind(&run.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Whether `run`, or one whose card it answers, works on text from outside.
    pub(crate) async fn is_untrusted(&self, run: &Run) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT untrusted FROM runs WHERE id = $1")
                .bind(&run.id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Whether the turn of the message `id` can repeat copied text.
    pub(crate) async fn repeats_shared(&self, id: i64) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages m JOIN turns t ON t.message_id = m.turn_id
                 WHERE m.id = $1 AND t.read_shared)",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Whether a tool gave the turn of `message` copied text before it.
    pub(crate) async fn read_shared_before(&self, message: &StoredMessage) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM tool_calls c JOIN messages m ON m.id = c.message_id
             WHERE m.chat_id = $1 AND m.turn_id = $2 AND m.id < $3 AND starts_with(c.output, $4))",
        )
        .bind(message.chat_id)
        .bind(message.turn_id)
        .bind(message.id)
        .bind(MARK)
        .fetch_one(&self.pool)
        .await?)
    }
}

/// Whether the reply of `run` can hold copied text: the run read some, or a turn that did is
/// still in `chat`. `outlives` says that the context has text of turns that may be gone.
async fn can_repeat(db: &mut PgConnection, run: &Run, chat: Uuid, outlives: bool) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE id = $1 AND read_shared)
             OR EXISTS (SELECT 1 FROM turns t JOIN messages m ON m.id = t.message_id
                 WHERE m.chat_id = $2 AND t.read_shared)
             OR $3 AND EXISTS (SELECT 1 FROM runs WHERE chat_id = $2 AND read_shared)",
    )
    .bind(&run.id)
    .bind(chat)
    .bind(outlives)
    .fetch_one(db)
    .await?)
}

/// Marks `turns` of `chat`, which `run` just saved, when they can hold copied text. Returns
/// those that were not marked before.
pub(super) async fn mark_turns(
    tx: &mut PgConnection,
    run: &Run,
    chat: Uuid,
    outlives: bool,
    turns: &[i64],
) -> Result<Vec<i64>> {
    if !can_repeat(tx, run, chat, outlives).await? {
        return Ok(Vec::new());
    }

    Ok(sqlx::query_scalar(
        "UPDATE turns SET read_shared = TRUE
         WHERE message_id = ANY($1) AND NOT read_shared RETURNING message_id",
    )
    .bind(turns)
    .fetch_all(tx)
    .await?)
}

/// The messages of `copy` as a chat keeps them.
pub(super) fn copied(copy: &SharedCopy) -> Result<Vec<Copied>> {
    copy.messages
        .iter()
        .map(|message| {
            Ok(Copied {
                from: message.from,
                text: pg_text(&message.text).into_owned(),
                sent_at: DateTime::from_timestamp_millis(message.sent_at)
                    .context("a copied message has no valid time")?,
            })
        })
        .collect()
}

/// Makes a chat of `user` from `copy`, which `from` sent and which was cleaned
/// when it came. Memory learns only from what comes after it.
pub(super) async fn insert_copied(
    tx: &mut PgConnection,
    user: &UserKey,
    from: &str,
    copy: &SharedCopy,
) -> Result<(Uuid, Vec<Bumped>)> {
    let chat = Uuid::new_v4();
    let messages = copied(copy)?;
    // Settled: no title is made from another person's text.
    sqlx::query(
        "INSERT INTO chats (id, kind, title, titled_at, title_settled, shared_from,
             newest_only)
         VALUES ($1, 'session', $2, now(), TRUE, $3, $4)",
    )
    .bind(chat)
    .bind(pg_text(&copy.title))
    .bind(from)
    .bind(is_too_long_to_quote(&messages))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO chat_members (chat_id, user_id) VALUES ($1, $2)")
        .bind(chat)
        .bind(user.as_ref())
        .execute(&mut *tx)
        .await?;

    let ids = insert_messages(tx, chat, &messages).await?;

    let mut context = Conversation::new();
    let quoted = ConversationEntry::user(quote(from, &messages));
    let read_to = mark_after(quoted.timestamp);
    context.add(quoted);
    sqlx::query("INSERT INTO sessions (chat_id, context, memory_watermark) VALUES ($1, $2, $3)")
        .bind(chat)
        .bind(serde_json::to_string(&context)?)
        .bind(read_to)
        .execute(&mut *tx)
        .await?;

    let readers = Readers::User(user.as_ref());
    let mut bumped = log_chat(tx, chat, UpdateOp::Chat, readers).await?;
    bumped.extend(log_messages(tx, chat, &ids, UpdateOp::Message, readers).await?);
    Ok((chat, bumped))
}

/// Saves the copied `messages` in `chat` and returns their ids. All go in at
/// once, as there can be thousands. A user message opens a turn for the apps,
/// but has no row in `turns`: no model ran it.
async fn insert_messages(
    tx: &mut PgConnection,
    chat: Uuid,
    messages: &[Copied],
) -> Result<Vec<i64>> {
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "SELECT nextval(pg_get_serial_sequence('messages', 'id')) FROM generate_series(1, $1)",
    )
    .bind(i64::try_from(messages.len())?)
    .fetch_all(&mut *tx)
    .await?;
    ids.sort_unstable();

    let mut turn = None;
    let mut turns = Vec::with_capacity(messages.len());
    let mut roles = Vec::with_capacity(messages.len());

    for (message, id) in messages.iter().zip(&ids) {
        let role = match message.from {
            Speaker::User => {
                turn = Some(*id);
                Role::User
            }
            Speaker::Assistant => Role::Assistant,
        };
        turns.push(turn);
        roles.push(<&str>::from(role));
    }

    let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
    let times: Vec<DateTime<Utc>> = messages.iter().map(|m| m.sent_at).collect();
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, turn_id, content, sent_at, copied)
         SELECT id, $1, role::message_role, turn_id, content, sent_at, TRUE
         FROM unnest($2::bigint[], $3::text[], $4::bigint[], $5::text[], $6::timestamptz[])
             AS m (id, role, turn_id, content, sent_at)",
    )
    .bind(chat)
    .bind(&ids)
    .bind(&roles)
    .bind(&turns)
    .bind(&texts)
    .bind(&times)
    .execute(&mut *tx)
    .await?;
    Ok(ids)
}

/// Quotes in `context` only the copied messages that `chat` still has. Returns
/// whether it changed: a compacted context holds no quote any more.
pub(super) async fn quote_again(
    tx: &mut PgConnection,
    chat: Uuid,
    context: &mut Conversation,
) -> Result<bool> {
    let Some(at) = context.entries().iter().position(is_quote) else {
        return Ok(false);
    };
    let from: Option<String> = sqlx::query_scalar("SELECT shared_from FROM chats WHERE id = $1")
        .bind(chat)
        .fetch_one(&mut *tx)
        .await?;
    let messages = sqlx::query(
        "SELECT role = 'user', content, sent_at FROM messages
         WHERE chat_id = $1 AND copied ORDER BY id",
    )
    .bind(chat)
    .fetch_all(&mut *tx)
    .await?
    .iter()
    .map(|row| {
        Ok(Copied {
            from: match row.try_get(0)? {
                true => Speaker::User,
                false => Speaker::Assistant,
            },
            text: row.try_get(1)?,
            sent_at: row.try_get(2)?,
        })
    })
    .collect::<Result<Vec<_>>>()?;

    if messages.is_empty() {
        context.entries_mut().remove(at);
        return Ok(true);
    }

    let entry = &mut context.entries_mut()[at];
    let quoted = ConversationEntry::user(quote(&from.unwrap_or_default(), &messages));
    entry.kind = quoted.kind;
    Ok(true)
}
