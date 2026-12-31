//! Chat sessions: the list, titles, turns and model contexts.

use super::{
    Store,
    chats::{SESSION_TITLE, delete_chat, touch},
    copied_chats::quote_again,
    updates::{Bumped, Readers, UpdateOp, log_chat, log_messages},
};
use crate::{account::user::UserKey, agent::shared_chat::MARK, protocol::Session, tools::renamed};
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use flashmind::core::{Conversation, ConversationEntry, EntryKind};
use sqlx::{PgConnection, Postgres, Row, Transaction, postgres::PgRow};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use uuid::Uuid;

/// `Store::surface_session` inside `tx`; returns what the change bumped.
pub(super) async fn surface_chat(
    tx: &mut PgConnection,
    chat: Uuid,
    user: &str,
) -> Result<Vec<Bumped>> {
    let marked = sqlx::query(
        "UPDATE chat_members SET unread = TRUE, archived = FALSE
         WHERE chat_id = $1 AND user_id = $2 AND (NOT unread OR archived)",
    )
    .bind(chat)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if marked == 0 {
        return Ok(Vec::new());
    }

    log_chat(tx, chat, UpdateOp::Chat, Readers::User(user)).await
}

/// Which turns `Store::delete_turn` removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnsToDelete {
    /// Only the turn at the given time.
    One,
    /// That turn and every turn after it.
    Onward,
}

/// What `Store::delete_turn` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletedTurn {
    Deleted,
    /// No session, or no user message at that time.
    NotFound,
    /// A run is in progress and would save over the change.
    Busy,
    /// It came with a shared chat, and removing it with all that follows is how
    /// apps send a message again: it is not the user's to send.
    Copied,
}

/// A session `Store::search_sessions` found, with its latest matching message.
pub struct FoundSession {
    pub session: Session,
    pub text: String,
    /// The user wrote it, rather than Thingy.
    pub from_user: bool,
}

/// One matching message from a cross-chat search.
#[derive(Debug, Clone)]
pub struct ChatMessageHit {
    pub chat: Uuid,
    pub title: String,
    /// The person who shared the chat chose its title.
    pub shared_title: bool,
    pub sent_at: DateTime<Utc>,
    pub from: String,
    pub text: String,
    /// It came with a shared chat, or is what the assistant or a tool said that can repeat one.
    pub copied: bool,
}

/// Time bounds for searching across a user's chats.
#[derive(Debug, Clone, Default)]
pub struct ChatSearchFilter {
    /// Only messages sent from this time on, inclusive.
    pub from: Option<DateTime<Utc>>,
    /// Only messages sent strictly before this time.
    pub before: Option<DateTime<Utc>>,
}

/// One user's session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    pub user: String,
    pub id: Uuid,
}

/// When a routine gives a chat its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineTitle {
    /// Always: the chat is the routine's own, or the assistant just set the routine up or changed it there.
    Always,
    /// Only when no routine names the chat yet, as for a routine replying in the chat it was set up from.
    IfUnnamed,
}

/// What a generated title was written from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleSource {
    /// Less than the whole chat, such as its first message: replaced once the chat goes quiet.
    Provisional,
    /// The whole chat: kept, whatever is said next.
    WholeChat,
}

/// A session's model context plus the stored text it came from, for change checks on write.
pub struct StoredContext {
    raw: String,
    pub conversation: Conversation,
}

fn session_ref(row: &PgRow) -> Result<SessionRef> {
    Ok(SessionRef {
        user: row.try_get(0)?,
        id: row.try_get(1)?,
    })
}

fn chat_message_hit(row: &PgRow) -> Result<ChatMessageHit> {
    Ok(ChatMessageHit {
        chat: row.try_get(0)?,
        title: row.try_get(1)?,
        sent_at: row.try_get(2)?,
        from: row.try_get(3)?,
        text: row.try_get(4)?,
        copied: row.try_get(5)?,
        shared_title: row.try_get(6)?,
    })
}

/// Removes the turn sent at `timestamp` (or everything onward with `Onward`) from a context; says whether found.
fn remove_turn(conversation: &mut Conversation, timestamp: i64, which: TurnsToDelete) -> bool {
    let is_user = |kind: &EntryKind| matches!(kind, EntryKind::User { .. });
    // Each turn opens with developer context (time, place, apps). A
    // compaction summary is not part of any turn and stays.
    let is_context =
        |kind: &EntryKind| matches!(kind, EntryKind::Developer { .. }) && !is_summary(kind);
    let entries = conversation.entries_mut();
    let asked = entries
        .iter()
        .position(|e| is_user(&e.kind) && e.timestamp.timestamp_millis() == timestamp);
    let Some(asked) = asked else {
        return match which {
            TurnsToDelete::One => false,
            TurnsToDelete::Onward => remove_since(entries, timestamp),
        };
    };
    let context_before = |at: usize| {
        entries[..at]
            .iter()
            .rev()
            .take_while(|e| is_context(&e.kind))
            .count()
    };
    let start = asked - context_before(asked);
    let next = match which {
        TurnsToDelete::One => entries[asked + 1..]
            .iter()
            .position(|e| is_user(&e.kind))
            .map(|i| asked + 1 + i),
        TurnsToDelete::Onward => None,
    };
    let end = next.map_or(entries.len(), |next| {
        next - context_before(next).min(next - asked - 1)
    });
    entries.drain(start..end);
    true
}

/// Removes what a compacted context still holds from `timestamp` (ms) on, when the turn sent then
/// is only in its summary, which stays; says whether anything went.
fn remove_since(entries: &mut Vec<ConversationEntry>, timestamp: i64) -> bool {
    let before = entries.len();
    entries
        .retain(|entry| is_summary(&entry.kind) || entry.timestamp.timestamp_millis() < timestamp);

    entries.len() < before
}

/// Whether an entry is the summary compaction left of older turns.
fn is_summary(kind: &EntryKind) -> bool {
    matches!(kind, EntryKind::Developer { tag, .. } if tag.as_deref() == Some("summary"))
}

/// Whether `chats c` has the title that came with a shared chat.
const SHARED_TITLE: &str =
    "c.shared_from IS NOT NULL AND NOT c.title_manual AND c.title_routine IS NULL";

/// Listed once a turn is saved or its first run is going, so it shows everywhere at once.
const SHOWN: &str = "(EXISTS (SELECT 1 FROM sessions s WHERE s.chat_id = c.id)
    OR EXISTS (SELECT 1 FROM runs r WHERE r.chat_id = c.id AND r.status = 'running'))";

/// Which sessions a list or search takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// Every session, alerts too (`ListSessions`, which released apps use).
    All,
    /// Sessions that are chats: alerts not replied to yet are left out.
    Chats,
}

impl Listing {
    /// A condition on `chats c`.
    fn condition(self) -> &'static str {
        match self {
            Listing::All => "TRUE",
            Listing::Chats => "NOT EXISTS (SELECT 1 FROM chat_alerts a WHERE a.chat_id = c.id)",
        }
    }
}

/// Session id, title, pinned, updated_at, bot_id, archived, unread, shared_from, newest_only and pin_order columns, reading `chats c` and `chat_members m`.
fn session_columns() -> String {
    format!(
        "c.id, {SESSION_TITLE}, m.pinned, c.updated_at, c.bot_id, m.archived, m.unread,
         c.shared_from, c.newest_only, m.pin_order"
    )
}

/// A session from the columns id, title, pinned, updated_at, bot_id, archived, unread, shared_from, newest_only and pin_order.
fn session(r: &PgRow) -> Result<Session> {
    Ok(Session {
        id: r.try_get::<Uuid, _>(0)?.to_string(),
        title: r.try_get(1)?,
        pinned: r.try_get(2)?,
        updated_at: r.try_get::<DateTime<Utc>, _>(3)?.timestamp_millis(),
        bot_id: r.try_get(4)?,
        archived: r.try_get(5)?,
        unread: r.try_get(6)?,
        shared_from: r.try_get(7)?,
        newest_only: r.try_get(8)?,
        pin_order: r.try_get(9)?,
    })
}

/// `query` with LIKE's wildcards escaped, so a percent sign matches itself.
fn like_pattern(query: &str) -> String {
    let mut pattern = String::with_capacity(query.len());

    for c in query.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }

    pattern
}

/// A pattern for each word of `query`, found anywhere in a text.
fn term_patterns(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|term| format!("%{}%", like_pattern(term)))
        .collect()
}

impl Store {
    pub(crate) async fn sessions(&self, user: &UserKey) -> Result<Vec<Session>> {
        self.listed_sessions(user, Listing::All).await
    }

    /// The sessions that are chats, as `sessions` lists them.
    pub(crate) async fn chats(&self, user: &UserKey) -> Result<Vec<Session>> {
        self.listed_sessions(user, Listing::Chats).await
    }

    async fn listed_sessions(&self, user: &UserKey, listing: Listing) -> Result<Vec<Session>> {
        // Archived chats have their own limit, so they never push others out.
        let rows = sqlx::query(&format!(
            "SELECT * FROM (
                 SELECT {}, c.seq, row_number() OVER (
                     PARTITION BY m.archived
                     ORDER BY m.pinned DESC,
                              CASE WHEN m.pinned THEN m.pin_order END ASC NULLS LAST,
                              CASE WHEN NOT m.pinned THEN c.seq END DESC,
                              c.id ASC) AS place
                 FROM chats c JOIN chat_members m ON m.chat_id = c.id
                 WHERE m.user_id = $1 AND c.kind = 'session' AND {SHOWN} AND {}
             ) listed
             WHERE place <= 200
             ORDER BY pinned DESC,
                      CASE WHEN pinned THEN pin_order END ASC NULLS LAST,
                      CASE WHEN NOT pinned THEN seq END DESC,
                      id ASC",
            session_columns(),
            listing.condition()
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(session).collect()
    }

    /// Session `chat` of `user` as listed; `None` when not theirs.
    pub(crate) async fn session_of(&self, user: &UserKey, chat: Uuid) -> Result<Option<Session>> {
        let row = sqlx::query(&format!(
            "SELECT {} FROM chats c
             JOIN chat_members m ON m.chat_id = c.id
             WHERE m.user_id = $1 AND c.id = $2 AND c.kind = 'session'",
            session_columns()
        ))
        .bind(user.as_ref())
        .bind(chat)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(session).transpose()
    }

    /// Up to `limit` sessions with a message containing `query` (case-insensitive), newest first, with the latest match.
    pub(crate) async fn search_sessions(
        &self,
        user: &UserKey,
        query: &str,
        limit: i64,
        listing: Listing,
    ) -> Result<Vec<FoundSession>> {
        let rows = sqlx::query(&format!(
            "SELECT {}, matched.content, matched.from_user
             FROM chats c JOIN chat_members m ON m.chat_id = c.id
             CROSS JOIN LATERAL (
                 SELECT string_agg(hit.content, E'\\n' ORDER BY term.ordinality) AS content,
                        bool_and(hit.role = 'user' AND NOT hit.copied) AS from_user
                 FROM unnest($2::text[]) WITH ORDINALITY AS term(pattern, ordinality)
                 CROSS JOIN LATERAL (
                     SELECT msg.content, msg.role, msg.copied FROM messages msg
                     WHERE msg.chat_id = c.id AND msg.role IN ('user', 'assistant')
                       AND msg.content ILIKE term.pattern ESCAPE '\\'
                     ORDER BY msg.id DESC LIMIT 1
                 ) hit
                 HAVING count(*) = cardinality($2::text[])
             ) matched
             WHERE m.user_id = $1 AND c.kind = 'session' AND {}
             ORDER BY c.updated_at DESC, c.id LIMIT $3",
            session_columns(),
            listing.condition()
        ))
        .bind(user.as_ref())
        .bind(term_patterns(query))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(FoundSession {
                    session: session(r)?,
                    text: r.try_get(10)?,
                    from_user: r.try_get(11)?,
                })
            })
            .collect()
    }

    /// Up to `limit` newest matching messages across all of `user`'s session chats, including
    /// tool outputs, capped at two hits per chat. Matches every whitespace-separated term in one
    /// message first; for multi-term queries with no single-message match, falls back to chats
    /// where every term appears in at least one message or tool output.
    pub(crate) async fn search_chat_messages(
        &self,
        user: &UserKey,
        query: &str,
        filter: &ChatSearchFilter,
        limit: i64,
    ) -> Result<Vec<ChatMessageHit>> {
        let patterns = term_patterns(query);
        let Some((first, rest)) = patterns.split_first() else {
            return Ok(Vec::new());
        };

        let rows = sqlx::query(&format!(
            "WITH candidates AS (
                 SELECT msg.id, msg.chat_id, msg.sent_at,
                        CASE WHEN msg.copied THEN 'shared ' ELSE '' END || CASE msg.role
                            WHEN 'user' THEN 'user'
                            WHEN 'scheduled' THEN 'routine'
                            WHEN 'member' THEN 'member ' || COALESCE(msg.author_name, '')
                            ELSE 'assistant'
                        END AS sender,
                        msg.content AS body, msg.copied
                 FROM messages msg
                 JOIN chats c ON c.id = msg.chat_id
                 JOIN chat_members m ON m.chat_id = c.id
                 WHERE m.user_id = $1 AND c.kind = 'session'
                   AND msg.role IN ('user', 'assistant', 'scheduled', 'member', 'beep')
                   AND ($4::timestamptz IS NULL OR msg.sent_at >= $4)
                   AND ($5::timestamptz IS NULL OR msg.sent_at < $5)
                   AND msg.content ILIKE $2 ESCAPE '\\'
                   AND NOT EXISTS (
                       SELECT 1 FROM unnest($3::text[]) AS term(pat)
                       WHERE NOT (msg.content ILIKE term.pat ESCAPE '\\')
                   )
                 UNION ALL
                 SELECT msg.id, msg.chat_id, msg.sent_at,
                        'tool ' || tc.name AS sender,
                        tc.output AS body, msg.copied
                 FROM messages msg
                 JOIN tool_calls tc ON tc.message_id = msg.id
                 JOIN chats c ON c.id = msg.chat_id
                 JOIN chat_members m ON m.chat_id = c.id
                 WHERE m.user_id = $1 AND c.kind = 'session'
                   AND msg.role = 'tool'
                   AND ($4::timestamptz IS NULL OR msg.sent_at >= $4)
                   AND ($5::timestamptz IS NULL OR msg.sent_at < $5)
                   AND (tc.output ILIKE $2 ESCAPE '\\' OR tc.name ILIKE $2 ESCAPE '\\')
                   AND NOT EXISTS (
                       SELECT 1 FROM unnest($3::text[]) AS term(pat)
                       WHERE NOT (tc.output ILIKE term.pat ESCAPE '\\' OR tc.name ILIKE term.pat ESCAPE '\\')
                   )
             ),
             ranked AS (
                 SELECT id, chat_id, sent_at, sender, body, copied,
                        row_number() OVER (PARTITION BY chat_id ORDER BY sent_at DESC, id DESC) AS per_chat
                 FROM candidates
             )
             SELECT r.chat_id, {SESSION_TITLE} AS title, r.sent_at, r.sender, r.body,
                    r.copied, {SHARED_TITLE}, r.id
             FROM ranked r
             JOIN chats c ON c.id = r.chat_id
             WHERE r.per_chat <= 2
             ORDER BY r.sent_at DESC, r.id DESC
             LIMIT $6"
        ))
        .bind(user.as_ref())
        .bind(first)
        .bind(rest)
        .bind(filter.from)
        .bind(filter.before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        if !rows.is_empty() || rest.is_empty() {
            return self.message_hits(&rows).await;
        }

        // Fall back to chats where every term appears across messages or tool outputs in that chat.
        let rows = sqlx::query(&format!(
            "SELECT c.id, {SESSION_TITLE} AS title, matched.sent_at, matched.sender, matched.body,
                    matched.copied, {SHARED_TITLE}, matched.id
             FROM chats c
             JOIN chat_members m ON m.chat_id = c.id
             CROSS JOIN LATERAL (
                 SELECT hit.id, hit.sent_at, hit.sender, hit.body, hit.copied
                 FROM (
                     SELECT DISTINCT ON (term.ordinality)
                            term.ordinality, msg.id, msg.sent_at, msg.copied,
                            CASE WHEN msg.copied THEN 'shared ' ELSE '' END || CASE msg.role
                                WHEN 'user' THEN 'user'
                                WHEN 'scheduled' THEN 'routine'
                                WHEN 'member' THEN 'member ' || COALESCE(msg.author_name, '')
                                WHEN 'tool' THEN 'tool ' || COALESCE(tc.name, '')
                                ELSE 'assistant'
                            END AS sender,
                            CASE msg.role
                                WHEN 'tool' THEN COALESCE(tc.output, '')
                                ELSE msg.content
                            END AS body
                     FROM unnest($2::text[]) WITH ORDINALITY AS term(pat, ordinality)
                     JOIN messages msg ON msg.chat_id = c.id
                     LEFT JOIN tool_calls tc ON tc.message_id = msg.id AND msg.role = 'tool'
                     WHERE msg.role IN ('user', 'assistant', 'scheduled', 'member', 'beep', 'tool')
                       AND ($3::timestamptz IS NULL OR msg.sent_at >= $3)
                       AND ($4::timestamptz IS NULL OR msg.sent_at < $4)
                       AND (
                           (msg.role <> 'tool' AND msg.content ILIKE term.pat ESCAPE '\\')
                           OR (msg.role = 'tool' AND (tc.output ILIKE term.pat ESCAPE '\\' OR tc.name ILIKE term.pat ESCAPE '\\'))
                       )
                     ORDER BY term.ordinality, msg.sent_at DESC, msg.id DESC
                 ) hit
                 ORDER BY hit.sent_at DESC, hit.id DESC
                 LIMIT 1
             ) matched
             WHERE m.user_id = $1 AND c.kind = 'session'
               AND (
                   SELECT count(*) FROM unnest($2::text[]) AS term(pat)
                   WHERE EXISTS (
                       SELECT 1 FROM messages msg
                       LEFT JOIN tool_calls tc ON tc.message_id = msg.id AND msg.role = 'tool'
                       WHERE msg.chat_id = c.id
                         AND msg.role IN ('user', 'assistant', 'scheduled', 'member', 'beep', 'tool')
                         AND ($3::timestamptz IS NULL OR msg.sent_at >= $3)
                         AND ($4::timestamptz IS NULL OR msg.sent_at < $4)
                         AND (
                             (msg.role <> 'tool' AND msg.content ILIKE term.pat ESCAPE '\\')
                             OR (msg.role = 'tool' AND (tc.output ILIKE term.pat ESCAPE '\\' OR tc.name ILIKE term.pat ESCAPE '\\'))
                         )
                   )
               ) = cardinality($2::text[])
             ORDER BY matched.sent_at DESC, c.id
             LIMIT $5"
        ))
        .bind(user.as_ref())
        .bind(&patterns)
        .bind(filter.from)
        .bind(filter.before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        self.message_hits(&rows).await
    }

    /// The matches in `rows`, each with whether it holds copied text, as
    /// `shared_chat::holding_shared` tells it. Only the rows found are looked
    /// up, as a turn can have thousands of results.
    async fn message_hits(&self, rows: &[PgRow]) -> Result<Vec<ChatMessageHit>> {
        let ids = rows
            .iter()
            .map(|row| row.try_get::<i64, _>(7))
            .collect::<Result<Vec<_>, _>>()?;
        let shared: HashSet<i64> = sqlx::query_scalar(
            "SELECT msg.id FROM messages msg
             JOIN chats c ON c.id = msg.chat_id
             LEFT JOIN turns t ON t.message_id = msg.turn_id
             WHERE msg.id = ANY($1) AND msg.role <> 'user' AND (
                 c.shared_from IS NOT NULL OR t.read_shared
                 OR msg.role = 'tool' AND EXISTS (
                     SELECT 1 FROM messages earlier
                     JOIN tool_calls result ON result.message_id = earlier.id
                     WHERE earlier.chat_id = msg.chat_id AND earlier.turn_id = msg.turn_id
                       AND earlier.id <= msg.id AND starts_with(result.output, $2)))",
        )
        .bind(&ids)
        .bind(MARK)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();

        rows.iter()
            .zip(&ids)
            .map(|(row, id)| {
                let mut hit = chat_message_hit(row)?;
                hit.copied |= shared.contains(id);
                Ok(hit)
            })
            .collect()
    }

    pub(crate) async fn rename_session(
        &self,
        user: &UserKey,
        chat: Uuid,
        title: &str,
    ) -> Result<bool> {
        if title.is_empty() || title.chars().count() > 200 {
            bail!("session title must be 1-200 characters");
        }

        if !self.owns_session(user, chat).await? {
            return Ok(false);
        }
        // A title the user chose is never replaced by a generated one.
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE chats SET title = $2, title_manual = TRUE, title_routine = NULL, titled_at = now()
             WHERE id = $1",
        )
        .bind(chat)
        .bind(title)
        .execute(&mut *tx)
        .await?;
        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::Members).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(true)
    }

    /// Stores a generated title unless the user or a routine named the session; returns whether stored.
    pub async fn set_generated_title(
        &self,
        session: &SessionRef,
        title: &str,
        source: TitleSource,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let stored = sqlx::query(
            "UPDATE chats SET title = $2, titled_at = now(), title_settled = $3, title_tries = 0,
                 title_tried_at = NULL
             WHERE id = $1 AND kind = 'session' AND NOT title_manual AND title_routine IS NULL",
        )
        .bind(session.id)
        .bind(title)
        .bind(source == TitleSource::WholeChat)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        self.finish_title(tx, session, stored == 1).await
    }

    /// Ends a naming of `session`, telling its members when a title was `stored`.
    async fn finish_title(
        &self,
        mut tx: Transaction<'_, Postgres>,
        session: &SessionRef,
        stored: bool,
    ) -> Result<bool> {
        let bumped = if stored {
            log_chat(&mut tx, session.id, UpdateOp::Chat, Readers::Members).await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        self.announce(&bumped);
        Ok(stored)
    }

    /// Names `session` after `routine`, its label, unless the user named it; returns whether the title changed.
    pub(crate) async fn title_from_routine(
        &self,
        session: &SessionRef,
        routine: Uuid,
        when: RoutineTitle,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let stored = sqlx::query(
            "UPDATE chats c SET title = cr.label, title_routine = cr.id, titled_at = now()
             FROM crons cr
             WHERE c.id = $1 AND c.kind = 'session' AND NOT c.title_manual
               AND cr.user_id = $2 AND cr.id = $3 AND cr.label <> ''
               AND EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = c.id AND m.user_id = $2)
               AND ($4 OR (c.title_routine IS NULL AND c.title IS NULL))
               AND (c.title IS DISTINCT FROM cr.label OR c.title_routine IS DISTINCT FROM cr.id)",
        )
        .bind(session.id)
        .bind(&session.user)
        .bind(routine.to_string())
        .bind(when == RoutineTitle::Always)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        self.finish_title(tx, session, stored == 1).await
    }

    /// Whether `session` has only its first run and no title yet.
    pub async fn needs_first_title(&self, session: &SessionRef) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM runs WHERE chat_id = $1) = 1
                AND EXISTS(SELECT 1 FROM chats WHERE id = $1 AND title IS NULL)",
        )
        .bind(session.id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Counts a failed try at a title of `session`, so the next one waits longer.
    pub(crate) async fn title_failed(&self, session: &SessionRef) -> Result<()> {
        sqlx::query(
            "UPDATE chats SET title_tries = title_tries + 1, title_tried_at = now() WHERE id = $1",
        )
        .bind(session.id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Sessions not yet titled from the whole chat and changed since any title, idle for `idle`, with no run; ones untouched for a day are skipped.
    /// After a failed try the wait is `idle`, doubling with each failure, or until the chat changes.
    pub async fn sessions_to_title(&self, idle: Duration) -> Result<Vec<SessionRef>> {
        let rows = sqlx::query(
            "SELECT m.user_id, c.id FROM chats c
             JOIN chat_members m ON m.chat_id = c.id
             JOIN sessions s ON s.chat_id = c.id
             WHERE c.kind = 'session'
               AND c.updated_at <= now() - make_interval(secs => $1)
               AND c.updated_at >= now() - interval '1 day'
               AND (c.titled_at IS NULL OR c.titled_at < c.updated_at)
               AND NOT c.title_settled
               AND NOT c.title_manual
               AND c.title_routine IS NULL
               AND (c.title_tried_at IS NULL OR c.title_tried_at < c.updated_at
                    OR c.title_tried_at <= now() - make_interval(
                        secs => $1 * power(2, LEAST(GREATEST(c.title_tries - 1, 0), 10))))
               AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.chat_id = c.id AND r.status = 'running')
             LIMIT 20",
        )
        .bind(idle.as_secs_f64())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(session_ref).collect()
    }

    /// The ones of `ids` that are the user's sessions.
    pub(crate) async fn existing_sessions(
        &self,
        user: &UserKey,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT c.id FROM chats c JOIN chat_members m ON m.chat_id = c.id
                 WHERE m.user_id = $1 AND c.kind = 'session' AND c.id = ANY($2) AND {SHOWN}"
        ))
        .bind(user.as_ref())
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn delete_session(&self, user: &UserKey, chat: Uuid) -> Result<bool> {
        Ok(self.delete_sessions(user, &[chat]).await? > 0)
    }

    /// Deletes sessions with their runs, messages and files; returns how many existed.
    pub(crate) async fn delete_sessions(&self, user: &UserKey, ids: &[Uuid]) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        let owned: Vec<Uuid> = sqlx::query_scalar(
            "SELECT c.id FROM chats c JOIN chat_members m ON m.chat_id = c.id
             WHERE m.user_id = $1 AND c.kind = 'session' AND c.id = ANY($2)
             ORDER BY c.id FOR UPDATE OF c",
        )
        .bind(user.as_ref())
        .bind(ids)
        .fetch_all(&mut *tx)
        .await?;
        let mut files = Vec::new();
        let mut bumped = Vec::new();

        for &chat in &owned {
            let gone = delete_chat(&mut tx, chat).await?;
            files.extend(gone.files);
            bumped.extend(gone.bumped);
        }

        tx.commit().await?;
        self.sessions_deleted.send_replace(());
        self.announce(&bumped);
        self.blobs.delete(&files).await?;
        Ok(owned.len() as u64)
    }

    /// Removes the turn sent at `timestamp` (ms) from messages and context, and later turns with `Onward`.
    pub(crate) async fn delete_turn(
        &self,
        user: &UserKey,
        chat: Uuid,
        timestamp: i64,
        which: TurnsToDelete,
    ) -> Result<DeletedTurn> {
        let mut tx = self.pool.begin().await?;
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT s.context FROM sessions s JOIN chat_members m ON m.chat_id = s.chat_id
             WHERE s.chat_id = $1 AND m.user_id = $2 FOR UPDATE OF s",
        )
        .bind(chat)
        .bind(user.as_ref())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(raw) = raw else {
            tx.rollback().await?;
            return Ok(DeletedTurn::NotFound);
        };
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE chat_id = $1 AND status = 'running')",
        )
        .bind(chat)
        .fetch_one(&mut *tx)
        .await?;

        if busy {
            tx.rollback().await?;
            return Ok(DeletedTurn::Busy);
        }
        // Times are stored to the microsecond and asked for to the millisecond.
        let opener: Option<(i64, bool)> = sqlx::query_as(
            "SELECT id, copied FROM messages WHERE chat_id = $1 AND turn_id = id
               AND sent_at >= $2 AND sent_at < $2 + interval '1 millisecond'
             ORDER BY id DESC LIMIT 1",
        )
        .bind(chat)
        .bind(DateTime::from_timestamp_millis(timestamp))
        .fetch_optional(&mut *tx)
        .await?;
        let Some((opener, copied)) = opener else {
            tx.rollback().await?;
            return Ok(DeletedTurn::NotFound);
        };

        if copied && which == TurnsToDelete::Onward {
            tx.rollback().await?;
            return Ok(DeletedTurn::Copied);
        }

        // The context may no longer hold the turn when it was compacted; a
        // summary of it stays.
        let mut context: Conversation = serde_json::from_str(&raw)?;
        let kept: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_id = $1 AND id < $2)",
        )
        .bind(chat)
        .bind(opener)
        .fetch_one(&mut *tx)
        .await?;
        // A copied turn is part of the quote, which is written again below.
        let mut changed = !copied && remove_turn(&mut context, timestamp, which);

        if which == TurnsToDelete::Onward && !kept {
            // No turn is left for a summary to describe.
            let entries = context.entries_mut();
            let before = entries.len();
            entries.retain(|entry| !is_summary(&entry.kind));
            changed |= entries.len() < before;

            // Its title was about what is gone, so the chat is titled again.
            sqlx::query("UPDATE chats SET title_settled = FALSE WHERE id = $1")
                .bind(chat)
                .execute(&mut *tx)
                .await?;
        }

        let which_messages = match which {
            TurnsToDelete::One => "turn_id = $2",
            TurnsToDelete::Onward => "id >= $2",
        };
        let gone: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT id FROM messages WHERE chat_id = $1 AND ({which_messages}) ORDER BY id"
        ))
        .bind(chat)
        .bind(opener)
        .fetch_all(&mut *tx)
        .await?;
        let pictures: Vec<String> =
            sqlx::query_scalar("DELETE FROM files WHERE message_id = ANY($1) RETURNING id")
                .bind(&gone)
                .fetch_all(&mut *tx)
                .await?;
        sqlx::query("DELETE FROM messages WHERE id = ANY($1)")
            .bind(&gone)
            .execute(&mut *tx)
            .await?;

        if copied {
            changed = quote_again(&mut tx, chat, &mut context).await?;
        }

        if changed {
            sqlx::query("UPDATE sessions SET context = $2 WHERE chat_id = $1")
                .bind(chat)
                .bind(serde_json::to_string(&context)?)
                .execute(&mut *tx)
                .await?;
        }

        let bumped =
            log_messages(&mut tx, chat, &gone, UpdateOp::Deleted, Readers::Members).await?;
        touch(&mut tx, chat).await?;
        tx.commit().await?;
        self.announce(&bumped);
        self.blobs.delete(&pictures).await?;
        Ok(DeletedTurn::Deleted)
    }

    pub(crate) async fn pin_session(
        &self,
        user: &UserKey,
        chat: Uuid,
        pinned: bool,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let existing: Option<(bool, Option<i64>)> = sqlx::query_as(
            "SELECT m.pinned, m.pin_order
             FROM chat_members m JOIN chats c ON c.id = m.chat_id
             WHERE m.chat_id = $1 AND m.user_id = $2 AND c.kind = 'session'
             FOR UPDATE OF m",
        )
        .bind(chat)
        .bind(user.as_ref())
        .fetch_optional(&mut *tx)
        .await?;

        let Some((was_pinned, old_order)) = existing else {
            tx.rollback().await?;
            return Ok(false);
        };

        let pin_order = if pinned {
            match old_order.filter(|_| was_pinned) {
                Some(order) => Some(order),
                None => {
                    let next: i64 = sqlx::query_scalar(
                        "SELECT COALESCE(MAX(pin_order), 0) + 1
                         FROM chat_members
                         WHERE user_id = $1 AND pinned",
                    )
                    .bind(user.as_ref())
                    .fetch_one(&mut *tx)
                    .await?;
                    Some(next)
                }
            }
        } else {
            None
        };

        sqlx::query(
            "UPDATE chat_members
             SET pinned = $3, pin_order = $4, kept_at = now()
             WHERE chat_id = $1 AND user_id = $2",
        )
        .bind(chat)
        .bind(user.as_ref())
        .bind(pinned)
        .bind(pin_order)
        .execute(&mut *tx)
        .await?;

        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(true)
    }

    pub(crate) async fn reorder_pinned_sessions(&self, user: &UserKey, ids: &[Uuid]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let pinned: Vec<(Uuid, Option<i64>)> = sqlx::query_as(
            "SELECT m.chat_id, m.pin_order
             FROM chat_members m JOIN chats c ON c.id = m.chat_id
             WHERE m.user_id = $1 AND m.pinned AND c.kind = 'session'
             ORDER BY m.pin_order ASC NULLS LAST, m.chat_id ASC
             FOR UPDATE OF m",
        )
        .bind(user.as_ref())
        .fetch_all(&mut *tx)
        .await?;

        if pinned.is_empty() {
            tx.rollback().await?;
            return Ok(());
        }

        let current: HashMap<Uuid, Option<i64>> = pinned.iter().copied().collect();
        let mut ordered = Vec::with_capacity(pinned.len());
        let mut seen = HashSet::with_capacity(pinned.len());

        for id in ids {
            if current.contains_key(id) && seen.insert(*id) {
                ordered.push(*id);
            }
        }

        for (id, _) in &pinned {
            if seen.insert(*id) {
                ordered.push(*id);
            }
        }

        let mut bumped = Vec::new();

        for (index, chat) in ordered.into_iter().enumerate() {
            let order = i64::try_from(index + 1).expect("pinned chat count fits i64");

            if current.get(&chat).copied().flatten() == Some(order) {
                continue;
            }

            sqlx::query(
                "UPDATE chat_members SET pin_order = $3 WHERE chat_id = $1 AND user_id = $2",
            )
            .bind(chat)
            .bind(user.as_ref())
            .bind(order)
            .execute(&mut *tx)
            .await?;
            bumped.extend(
                log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?,
            );
        }

        tx.commit().await?;

        if !bumped.is_empty() {
            self.announce(&bumped);
        }

        Ok(())
    }

    pub(crate) async fn archive_session(
        &self,
        user: &UserKey,
        chat: Uuid,
        archived: bool,
    ) -> Result<bool> {
        if !self.owns_session(user, chat).await? {
            return Ok(false);
        }

        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE chat_members SET archived = $3, kept_at = now() WHERE chat_id = $1 AND user_id = $2")
            .bind(chat)
            .bind(user.as_ref())
            .bind(archived)
            .execute(&mut *tx)
            .await?;
        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(true)
    }

    /// Clears the unread mark of `chat`; `false` when the user has no such chat.
    pub(crate) async fn read_session(&self, user: &UserKey, chat: Uuid) -> Result<bool> {
        self.mark_session(user, chat, false).await
    }

    /// Marks `chat` unread; `false` when the user has no such chat.
    pub(crate) async fn unread_session(&self, user: &UserKey, chat: Uuid) -> Result<bool> {
        self.mark_session(user, chat, true).await
    }

    /// Marks `chat` unread and unarchives it, as something in it waits for the user.
    pub(crate) async fn surface_session(&self, user: &UserKey, chat: Uuid) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let bumped = surface_chat(&mut tx, chat, user.as_ref()).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(())
    }

    async fn mark_session(&self, user: &UserKey, chat: Uuid, unread: bool) -> Result<bool> {
        if !self.owns_session(user, chat).await? {
            return Ok(false);
        }

        let mut tx = self.pool.begin().await?;
        let marked = sqlx::query(
            "UPDATE chat_members SET unread = $3, kept_at = now()
             WHERE chat_id = $1 AND user_id = $2 AND unread <> $3",
        )
        .bind(chat)
        .bind(user.as_ref())
        .bind(unread)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if marked == 0 {
            return Ok(true);
        }

        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(true)
    }

    /// Archives every chat idle since before `cutoff` and returns how many. Kept: pinned or
    /// unread chats, alerts, and chats with a run or a card still asking.
    pub async fn archive_idle(&self, cutoff: DateTime<Utc>) -> Result<usize> {
        const IDLE: &str = "c.id = m.chat_id AND c.kind = 'session'
            AND NOT m.archived AND NOT m.pinned AND NOT m.unread
            AND greatest(c.updated_at, m.kept_at) < $1
            AND NOT EXISTS (SELECT 1 FROM chat_alerts a WHERE a.chat_id = c.id)
            AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.chat_id = c.id
                AND (r.status = 'running' OR r.resume_after IS NOT NULL))
            AND NOT EXISTS (SELECT 1 FROM messages a
                WHERE a.chat_id = c.id AND a.role = 'approval')";

        let idle = sqlx::query(&format!(
            "SELECT m.chat_id, m.user_id FROM chat_members m, chats c WHERE {IDLE}"
        ))
        .bind(cutoff)
        .fetch_all(&self.pool)
        .await?;
        let mut archived = 0;

        // One transaction each, so no sweep holds several users' update counters at once.
        for row in idle {
            let chat: Uuid = row.try_get(0)?;
            let user: String = row.try_get(1)?;
            let mut tx = self.pool.begin().await?;
            // Checked again: the chat may have woken since it was listed.
            let updated = sqlx::query(&format!(
                "UPDATE chat_members m SET archived = TRUE FROM chats c
                 WHERE {IDLE} AND m.chat_id = $2 AND m.user_id = $3"
            ))
            .bind(cutoff)
            .bind(chat)
            .bind(&user)
            .execute(&mut *tx)
            .await?
            .rows_affected();

            if updated == 0 {
                continue;
            }

            let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(&user)).await?;
            tx.commit().await?;
            self.announce(&bumped);
            archived += 1;
        }

        Ok(archived)
    }

    /// Restores the chat of run `run_id`, for a message sent into it.
    pub(crate) async fn restore_run_chat(&self, user: &UserKey, run_id: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let chat: Option<Uuid> = sqlx::query_scalar(
            "UPDATE chat_members m SET archived = FALSE FROM runs r
             WHERE r.id = $1 AND r.user_id = $2 AND m.chat_id = r.chat_id
               AND m.user_id = $2 AND m.archived
             RETURNING m.chat_id",
        )
        .bind(run_id)
        .bind(user.as_ref())
        .fetch_optional(&mut *tx)
        .await?;

        let Some(chat) = chat else {
            return Ok(());
        };
        let bumped = log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user.as_ref())).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(())
    }

    /// What the model sees for a session.
    pub(crate) async fn context(
        &self,
        user: &UserKey,
        chat: Uuid,
    ) -> Result<Option<StoredContext>> {
        self.context_of(user.as_ref(), chat).await
    }

    /// The context of a session the store picked for a sweep.
    pub async fn session_context(&self, session: &SessionRef) -> Result<Option<StoredContext>> {
        self.context_of(&session.user, session.id).await
    }

    async fn context_of(&self, user: &str, chat: Uuid) -> Result<Option<StoredContext>> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT s.context FROM sessions s JOIN chat_members m ON m.chat_id = s.chat_id
             WHERE s.chat_id = $1 AND m.user_id = $2",
        )
        .bind(chat)
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(|raw| {
            let mut conversation: Conversation = serde_json::from_str(&raw)?;
            renamed::update_calls(&mut conversation);
            Ok(StoredContext { raw, conversation })
        })
        .transpose()
    }

    /// The time of the last context entry `session`'s memories were captured from, if any.
    pub async fn memory_watermark(&self, session: &SessionRef) -> Result<Option<DateTime<Utc>>> {
        Ok(sqlx::query_scalar(
            "SELECT s.memory_watermark FROM sessions s JOIN chat_members m ON m.chat_id = s.chat_id
             WHERE s.chat_id = $1 AND m.user_id = $2",
        )
        .bind(session.id)
        .bind(&session.user)
        .fetch_optional(&self.pool)
        .await?
        .flatten())
    }

    /// Sets `session`'s memory watermark to `at` unless it has one, so a turn that is never
    /// captured itself is still read by the next capture of the chat.
    pub async fn init_memory_watermark(
        &self,
        session: &SessionRef,
        at: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE sessions SET memory_watermark = COALESCE(memory_watermark, $3)
             WHERE chat_id = $1
               AND EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = $1 AND m.user_id = $2)",
        )
        .bind(session.id)
        .bind(&session.user)
        .bind(at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Moves `session`'s memory watermark to `to`, never back.
    pub async fn advance_memory_watermark(
        &self,
        session: &SessionRef,
        to: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE sessions SET memory_watermark = GREATEST(memory_watermark, $3)
             WHERE chat_id = $1
               AND EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = $1 AND m.user_id = $2)",
        )
        .bind(session.id)
        .bind(&session.user)
        .bind(to)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Replaces the context with its compacted form unless changed since `before`; returns whether replaced.
    pub async fn save_compacted(
        &self,
        session: &SessionRef,
        before: &StoredContext,
        compacted: &Conversation,
    ) -> Result<bool> {
        let compacted = serde_json::to_string(compacted)?;
        let changed = sqlx::query(
            "UPDATE sessions SET context = $1, context_tokens = 0
             WHERE chat_id = $2 AND context = $3",
        )
        .bind(compacted)
        .bind(session.id)
        .bind(&before.raw)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed == 1)
    }

    /// The size of `chat`'s last prompt, as compaction counts it; `None` when
    /// no turn has measured it since the chat began or was last compacted.
    pub async fn context_tokens(&self, chat: Uuid) -> Result<Option<u32>> {
        let tokens: Option<i64> =
            sqlx::query_scalar("SELECT context_tokens FROM sessions WHERE chat_id = $1")
                .bind(chat)
                .fetch_optional(&self.pool)
                .await?;
        Ok(tokens
            .filter(|tokens| *tokens > 0)
            .map(|tokens| u32::try_from(tokens).unwrap_or(u32::MAX)))
    }
}

/// Gives the chats named after routine `routine` of `user` its label again, after a rename.
/// Chats the user named keep their title.
pub(super) async fn follow_routine_label(
    tx: &mut PgConnection,
    user: &str,
    routine: &str,
) -> Result<Vec<Bumped>> {
    let chats: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE chats c SET title = cr.label, titled_at = now()
         FROM crons cr
         WHERE c.title_routine = cr.id AND cr.user_id = $1 AND cr.id = $2
           AND c.kind = 'session' AND NOT c.title_manual AND cr.label <> ''
           AND c.title IS DISTINCT FROM cr.label
           AND EXISTS (SELECT 1 FROM chat_members m WHERE m.chat_id = c.id AND m.user_id = $1)
         RETURNING c.id",
    )
    .bind(user)
    .bind(routine)
    .fetch_all(&mut *tx)
    .await?;
    let mut bumped = Vec::new();

    for chat in chats {
        bumped.extend(log_chat(&mut *tx, chat, UpdateOp::Chat, Readers::Members).await?);
    }

    Ok(bumped)
}
