//! Chat steps as apps show them, one row each; a turn's steps point at its opening message, which holds `turns`.

use super::{
    Store, pg_text,
    updates::{Bumped, Readers, UpdateOp, log_messages},
};
use crate::{
    account::user::UserKey,
    agent::steps::{self, Detail, brief_arguments, leaves_output},
    protocol::{
        Approval, ApprovalField, AutoPick, ChatMessage, ImageRef, Mention, MessageBody,
        SessionPage, SyncSession, SyncedTurn, ToolArguments, ToolLabel, TurnInfo, TurnRevision,
        TurnThought,
    },
};
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use flashmind::types::ReasoningLevel;
use sqlx::{Connection, PgConnection, Row, postgres::PgRow};
use std::{borrow::Cow, collections::HashMap};
use uuid::Uuid;

/// What a message is, as `messages.role` names it.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::AsRefStr,
    strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Tool,
    Scheduled,
    Approval,
    Member,
    /// Stored as `beep`, the value the `message_role` type has.
    #[strum(serialize = "beep")]
    Thingy,
}

/// What a turn ran with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnRecord {
    /// Empty when not recorded.
    pub model: String,
    /// What Jev picked the thinking at, when it picked the model.
    pub auto_thinking: Option<ReasoningLevel>,
    /// Every step's reasoning, oldest first.
    pub reasoning: String,
    pub memory_score: Option<f64>,
    /// The same reasoning in pieces, placed among the turn's messages.
    pub thoughts: Vec<TurnThought>,
    /// Its reply can hold a chat that another person shared. `Store::finish` finds that out.
    pub read_shared: bool,
}

impl TurnRecord {
    /// The reasoning whole and in pieces; slim, only once.
    fn to_wire(&self, detail: Detail) -> TurnInfo {
        let twice = detail == Detail::Slim && !self.thoughts.is_empty();
        TurnInfo {
            model: self.model.clone(),
            auto: self.auto_thinking.map(|thinking| AutoPick {
                model: self.model.clone(),
                thinking,
            }),
            reasoning: if twice {
                String::new()
            } else {
                self.reasoning.clone()
            },
            memory_score: self.memory_score,
            thoughts: self.thoughts.clone(),
            read_shared: self.read_shared,
        }
    }
}

/// A piece of reasoning among steps to save: it comes right before
/// `steps[at]`, or at the end of the turn before when `at` is the length of
/// the steps or that step opens a turn. Before an approval it also counts
/// as at the end, since the card goes once answered.
#[derive(Debug, Clone, PartialEq)]
pub struct StepThought {
    pub at: usize,
    pub text: String,
}

/// One step of a session turn to save.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub sent_at: DateTime<Utc>,
    pub body: StepBody,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepBody {
    /// Opens a turn.
    User {
        content: String,
        turn: TurnRecord,
    },
    /// Opens a turn a routine or an event started.
    Scheduled {
        label: String,
        turn: TurnRecord,
    },
    Assistant {
        content: String,
    },
    Tool {
        call_id: String,
        name: String,
        output: String,
        success: bool,
        /// What it showed while running, such as "Recalling memories"; empty when not recorded.
        description: String,
        /// What it was called with, as JSON cut to `MAX_TOOL_ARGUMENTS`; empty when not recorded.
        arguments: String,
    },
    /// The turn stopped to ask before a tool call.
    Approval {
        query_id: String,
        approval: Approval,
    },
}

/// The most turns a `SyncSession` page holds.
const PAGE_TURNS: u32 = 50;
/// What a tool step keeps when its output could not be saved.
const UNSAVED_OUTPUT: &str = "(The output could not be saved.)";

impl Step {
    /// The step without what it ran with or returned, for when Postgres refuses it.
    fn bare(&self) -> Self {
        let body = match &self.body {
            StepBody::User { content, .. } => StepBody::User {
                content: content.clone(),
                turn: TurnRecord::default(),
            },
            StepBody::Scheduled { label, .. } => StepBody::Scheduled {
                label: label.clone(),
                turn: TurnRecord::default(),
            },
            StepBody::Assistant { content } => StepBody::Assistant {
                content: content.clone(),
            },
            StepBody::Tool {
                call_id,
                name,
                success,
                ..
            } => StepBody::Tool {
                call_id: call_id.clone(),
                name: name.clone(),
                output: UNSAVED_OUTPUT.to_owned(),
                success: *success,
                description: String::new(),
                arguments: String::new(),
            },
            StepBody::Approval { query_id, approval } => StepBody::Approval {
                query_id: query_id.clone(),
                approval: Approval {
                    fields: Vec::new(),
                    arguments: String::new(),
                    ..approval.clone()
                },
            },
        };
        Self {
            sent_at: self.sent_at,
            body,
        }
    }
}

impl StepBody {
    fn role(&self) -> Role {
        match self {
            Self::User { .. } => Role::User,
            Self::Scheduled { .. } => Role::Scheduled,
            Self::Assistant { .. } => Role::Assistant,
            Self::Tool { .. } => Role::Tool,
            Self::Approval { .. } => Role::Approval,
        }
    }

    /// Whether this step opens a turn.
    pub fn opens_turn(&self) -> bool {
        self.turn().is_some()
    }

    fn turn(&self) -> Option<&TurnRecord> {
        match self {
            Self::User { turn, .. } | Self::Scheduled { turn, .. } => Some(turn),
            _ => None,
        }
    }

    fn content(&self) -> &str {
        match self {
            Self::User { content, .. } | Self::Assistant { content } => content,
            Self::Scheduled { label, .. } => label,
            Self::Tool { .. } | Self::Approval { .. } => "",
        }
    }
}

/// A stored message with what its role adds.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredMessage {
    pub id: i64,
    pub chat_id: Uuid,
    pub turn_id: Option<i64>,
    pub sent_at: DateTime<Utc>,
    /// Who wrote it; `None` for Thingy and its steps.
    pub author_id: Option<String>,
    /// It came with a chat that another person shared: neither the user nor
    /// Thingy wrote it, whatever its body says.
    pub copied: bool,
    /// A webhook posted it; whether its call was signed.
    pub post_signed: Option<bool>,
    pub body: StoredBody,
    /// The pictures sent with it, in order.
    pub images: Vec<ImageRef>,
    /// `@` picks sent with it, in order.
    pub mentions: Vec<Mention>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StoredBody {
    User {
        content: String,
        turn: TurnRecord,
    },
    Scheduled {
        label: String,
        turn: TurnRecord,
    },
    Assistant {
        content: String,
    },
    Tool {
        call_id: String,
        name: String,
        output: String,
        success: bool,
        /// What it showed while running, such as "Recalling memories"; empty when not recorded.
        description: String,
        /// What it was called with, as JSON; empty when not recorded.
        arguments: String,
    },
    Approval {
        query_id: String,
        approval: Approval,
    },
    /// A group member's message.
    Member {
        name: String,
        content: String,
    },
    /// Thingy's reply in a group.
    Thingy {
        content: String,
    },
}

impl From<StepBody> for StoredBody {
    fn from(step: StepBody) -> Self {
        match step {
            StepBody::User { content, turn } => Self::User { content, turn },
            StepBody::Scheduled { label, turn } => Self::Scheduled { label, turn },
            StepBody::Assistant { content } => Self::Assistant { content },
            StepBody::Tool {
                call_id,
                name,
                output,
                success,
                description,
                arguments,
            } => Self::Tool {
                call_id,
                name,
                output,
                success,
                description,
                arguments,
            },
            StepBody::Approval { query_id, approval } => Self::Approval { query_id, approval },
        }
    }
}

impl StoredMessage {
    /// In milliseconds since the epoch.
    pub fn timestamp(&self) -> i64 {
        self.sent_at.timestamp_millis()
    }

    /// The message as `viewer` reads it.
    pub fn to_wire(&self, viewer: &str, detail: Detail) -> ChatMessage {
        let body = match &self.body {
            StoredBody::User { content, turn } => MessageBody::User {
                content: content.clone(),
                images: self.images.clone(),
                turn: turn.to_wire(detail),
            },
            StoredBody::Scheduled { label, turn } => MessageBody::Scheduled {
                label: label.clone(),
                turn: turn.to_wire(detail),
            },
            StoredBody::Assistant { content } => MessageBody::Assistant {
                content: content.clone(),
            },
            StoredBody::Tool {
                call_id,
                name,
                output,
                success,
                description,
                arguments,
            } => match detail {
                Detail::Full => MessageBody::Tool {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    output: output.clone(),
                    success: *success,
                },
                Detail::Slim => MessageBody::ToolStep {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    success: *success,
                    label: description.clone(),
                    arguments: brief_arguments(arguments),
                    output: (!leaves_output(name, description)).then(|| output.clone()),
                },
            },
            StoredBody::Approval { query_id, approval } => MessageBody::Approval {
                query_id: query_id.clone(),
                approval: approval.clone(),
            },
            StoredBody::Member { name, content } => MessageBody::Member {
                name: name.clone(),
                you: self.author_id.as_deref() == Some(viewer),
                content: content.clone(),
                images: self.images.clone(),
            },
            StoredBody::Thingy { content } => MessageBody::Thingy {
                content: content.clone(),
            },
        };
        ChatMessage {
            id: self.id,
            turn_id: self.turn_id,
            timestamp: self.timestamp(),
            // A signed caller is trusted to be drawn as a reply.
            copied: self.copied && self.post_signed != Some(true),
            posted: self.post_signed.is_some(),
            mentions: self.mentions.clone(),
            body,
        }
    }
}

/// The columns `stored` reads, from `messages m` and its side tables.
const COLUMNS: &str = "m.id, m.chat_id, m.turn_id, m.sent_at, m.author_id, m.author_name,
    m.role::text, m.content, t.model, t.auto_thinking::text, t.reasoning, t.memory_score,
    c.call_id, c.name, c.output, c.success, a.query_id, a.app, a.action,
    c.description, t.thoughts, a.arguments, c.arguments, m.copied, t.read_shared, m.mentions, m.post_signed";

const JOINS: &str = "messages m
    LEFT JOIN turns t ON t.message_id = m.id
    LEFT JOIN tool_calls c ON c.message_id = m.id
    LEFT JOIN approvals a ON a.message_id = m.id";

fn turn_record(row: &PgRow) -> Result<TurnRecord> {
    let thinking: Option<String> = row.try_get(9)?;
    Ok(TurnRecord {
        model: row.try_get::<Option<String>, _>(8)?.unwrap_or_default(),
        auto_thinking: thinking.and_then(|level| level.parse().ok()),
        reasoning: row.try_get::<Option<String>, _>(10)?.unwrap_or_default(),
        memory_score: row.try_get(11)?,
        thoughts: read_thoughts(row.try_get(20)?),
        read_shared: row.try_get::<Option<bool>, _>(24)?.unwrap_or_default(),
    })
}

/// `thoughts` as `turns.thoughts` keeps them.
fn thoughts_value(thoughts: &[TurnThought]) -> Result<serde_json::Value> {
    let kept: Vec<TurnThought> = thoughts
        .iter()
        .map(|thought| TurnThought {
            before: thought.before,
            text: pg_text(&thought.text).into_owned(),
        })
        .collect();
    Ok(serde_json::to_value(kept)?)
}

/// The thoughts a `turns.thoughts` value lists; none when it is unreadable.
fn read_thoughts(value: Option<serde_json::Value>) -> Vec<TurnThought> {
    value
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

/// `mentions` as `messages.mentions` keeps them.
fn mentions_value(mentions: &[Mention]) -> Result<serde_json::Value> {
    let kept: Vec<Mention> = mentions
        .iter()
        .map(|mention| Mention {
            kind: mention.kind,
            id: pg_text(&mention.id).into_owned(),
            name: pg_text(&mention.name).into_owned(),
        })
        .collect();
    Ok(serde_json::to_value(kept)?)
}

/// The `@` picks a `messages.mentions` value lists; none when it is unreadable.
fn read_mentions(value: Option<serde_json::Value>) -> Vec<Mention> {
    value
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn stored(row: &PgRow) -> Result<StoredMessage> {
    let role: &str = row.try_get(6)?;
    let role = role
        .parse::<Role>()
        .map_err(|_| anyhow!("unknown message role {role}"))?;
    let content: String = row.try_get(7)?;
    let body = match role {
        Role::User => StoredBody::User {
            content,
            turn: turn_record(row)?,
        },
        Role::Scheduled => StoredBody::Scheduled {
            label: content,
            turn: turn_record(row)?,
        },
        Role::Assistant => StoredBody::Assistant { content },
        Role::Tool => StoredBody::Tool {
            call_id: row.try_get(12)?,
            name: row.try_get(13)?,
            output: row.try_get(14)?,
            success: row.try_get(15)?,
            description: row.try_get(19)?,
            arguments: row.try_get(22)?,
        },
        Role::Approval => StoredBody::Approval {
            query_id: row.try_get(16)?,
            approval: Approval {
                app: row.try_get(17)?,
                action: row.try_get(18)?,
                fields: Vec::new(),
                arguments: row.try_get::<Option<String>, _>(21)?.unwrap_or_default(),
            },
        },
        Role::Member => StoredBody::Member {
            name: row.try_get::<Option<String>, _>(5)?.unwrap_or_default(),
            content,
        },
        Role::Thingy => StoredBody::Thingy { content },
    };
    Ok(StoredMessage {
        id: row.try_get(0)?,
        chat_id: row.try_get(1)?,
        turn_id: row.try_get(2)?,
        sent_at: row.try_get(3)?,
        author_id: row.try_get(4)?,
        copied: row.try_get(23)?,
        post_signed: row.try_get(26)?,
        body,
        images: Vec::new(),
        mentions: read_mentions(row.try_get(25)?),
    })
}

/// Saves `steps` in `chat` in order, returning ids; steps before the first turn opener belong to `turn`.
/// A step Postgres refuses is saved again without what it ran with or
/// returned, so one bad row does not lose the turn.
pub(super) async fn insert_steps(
    tx: &mut PgConnection,
    chat: Uuid,
    author: &str,
    steps: &[Step],
    mut turn: Option<i64>,
) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(steps.len());

    for step in steps {
        let mut point = Connection::begin(&mut *tx).await?;
        let id = match insert_step(&mut point, chat, author, step, turn).await {
            Ok(id) => {
                point.commit().await?;
                id
            }
            Err(error) => {
                point.rollback().await?;
                log::warn!("unable to save a step, saving it bare: {error:#}; chat={chat}");
                insert_step(&mut *tx, chat, author, &step.bare(), turn).await?
            }
        };

        if step.body.opens_turn() {
            turn = Some(id);
        }

        ids.push(id);
    }

    Ok(ids)
}

/// Saves one step of `insert_steps`, in turn `turn` unless it opens one.
async fn insert_step(
    tx: &mut PgConnection,
    chat: Uuid,
    author: &str,
    step: &Step,
    turn: Option<i64>,
) -> Result<i64> {
    let opens = step.body.opens_turn();
    let id: i64 = sqlx::query_scalar(
        "WITH next AS (SELECT nextval(pg_get_serial_sequence('messages', 'id')) AS id)
         INSERT INTO messages (id, chat_id, role, turn_id, author_id, content, sent_at)
         SELECT id, $1, $2::message_role, CASE WHEN $3 THEN id ELSE $4 END, $5, $6, $7
         FROM next RETURNING id",
    )
    .bind(chat)
    .bind(step.body.role().as_ref())
    .bind(opens)
    .bind(turn)
    .bind(matches!(step.body, StepBody::User { .. }).then_some(author))
    .bind(pg_text(step.body.content()))
    .bind(step.sent_at)
    .fetch_one(&mut *tx)
    .await?;

    match &step.body {
        StepBody::User { turn, .. } | StepBody::Scheduled { turn, .. } => {
            sqlx::query(
                "INSERT INTO turns (message_id, model, auto_thinking, reasoning, memory_score)
                 VALUES ($1, $2, $3::reasoning_level, $4, $5)",
            )
            .bind(id)
            .bind(pg_text(&turn.model))
            .bind(turn.auto_thinking.map(|level| level.to_string()))
            .bind(pg_text(&turn.reasoning))
            .bind(turn.memory_score)
            .execute(&mut *tx)
            .await?;
            // Set apart: the backfill writes turns before the migration
            // that adds the column, and never with thoughts.
            if !turn.thoughts.is_empty() {
                sqlx::query("UPDATE turns SET thoughts = $2 WHERE message_id = $1")
                    .bind(id)
                    .bind(thoughts_value(&turn.thoughts)?)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        StepBody::Tool {
            call_id,
            name,
            output,
            success,
            description,
            arguments,
        } => {
            sqlx::query(
                "INSERT INTO tool_calls (message_id, call_id, name, output, success)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(id)
            .bind(pg_text(call_id))
            .bind(pg_text(name))
            .bind(pg_text(output))
            .bind(success)
            .execute(&mut *tx)
            .await?;
            // Set apart: the backfill writes tool
            // calls before the migration that adds the column, and
            // never with a description.
            if !description.is_empty() {
                sqlx::query("UPDATE tool_calls SET description = $2 WHERE message_id = $1")
                    .bind(id)
                    .bind(pg_text(description))
                    .execute(&mut *tx)
                    .await?;
            }
            if !arguments.is_empty() {
                sqlx::query("UPDATE tool_calls SET arguments = $2 WHERE message_id = $1")
                    .bind(id)
                    .bind(pg_text(arguments))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        StepBody::Approval { query_id, approval } => {
            sqlx::query(
                "INSERT INTO approvals (message_id, query_id, app, action)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(id)
            .bind(pg_text(query_id))
            .bind(pg_text(&approval.app))
            .bind(pg_text(&approval.action))
            .execute(&mut *tx)
            .await?;

            // The transcript backfill saves cards before the column exists, and with none.
            if !approval.arguments.is_empty() {
                sqlx::query("UPDATE approvals SET arguments = $2 WHERE message_id = $1")
                    .bind(id)
                    .bind(pg_text(&approval.arguments))
                    .execute(&mut *tx)
                    .await?;
            }

            let labels: Vec<Cow<'_, str>> = approval
                .fields
                .iter()
                .map(|field| pg_text(&field.label))
                .collect();
            let values: Vec<Cow<'_, str>> = approval
                .fields
                .iter()
                .map(|field| pg_text(&field.value))
                .collect();
            let items: Vec<Option<i32>> = approval
                .fields
                .iter()
                .map(|field| field.item.and_then(|item| i32::try_from(item).ok()))
                .collect();
            let emails: Vec<Option<String>> = approval
                .fields
                .iter()
                .map(|field| {
                    field
                        .email
                        .as_ref()
                        .and_then(|email| serde_json::to_string(email).ok())
                })
                .collect();
            sqlx::query(
                "INSERT INTO approval_fields (message_id, position, label, value, item, email)
                 SELECT $1, n - 1, label, value, item, email::jsonb
                 FROM unnest($2::text[], $3::text[], $4::int[], $5::text[])
                     WITH ORDINALITY f (label, value, item, email, n)",
            )
            .bind(id)
            .bind(&labels)
            .bind(&values)
            .bind(&items)
            .bind(&emails)
            .execute(&mut *tx)
            .await?;
        }
        StepBody::Assistant { .. } => {}
    }

    Ok(id)
}

/// The newest turn of `chat`, the one an answered approval carries on.
pub(super) async fn latest_turn(tx: &mut PgConnection, chat: Uuid) -> Result<Option<i64>> {
    Ok(
        // A webhook can post between a card and its answer; that turn is not the run's.
        sqlx::query_scalar(
            "SELECT max(m.id) FROM messages m WHERE m.chat_id = $1 AND m.turn_id = m.id
                 AND NOT EXISTS (SELECT 1 FROM messages p
                     WHERE p.chat_id = $1 AND p.turn_id = m.id AND p.copied
                         AND m.role = 'scheduled')",
        )
        .bind(chat)
        .fetch_one(&mut *tx)
        .await?,
    )
}

/// Puts `thoughts` of the just saved `steps`, whose ids are `ids`, on their
/// turns: `carried` for those before the first opener. A thought kept at the
/// end of a turn that `steps` add to goes before the first step added.
/// Returns whether `carried` changed.
pub(super) async fn add_thoughts(
    tx: &mut PgConnection,
    steps: &[Step],
    ids: &[i64],
    carried: Option<i64>,
    thoughts: &[StepThought],
) -> Result<bool> {
    // The turn each step is in, and the first step each turn gained here.
    let mut turn = carried;
    let mut turns = Vec::with_capacity(steps.len());
    let mut gained: Vec<(i64, i64)> = Vec::new();

    for (step, id) in steps.iter().zip(ids) {
        if step.body.opens_turn() {
            turn = Some(*id);
        } else if let Some(turn) = turn
            && !matches!(step.body, StepBody::Approval { .. })
            && !gained.iter().any(|(t, _)| *t == turn)
        {
            gained.push((turn, *id));
        }

        turns.push(turn);
    }

    let mut placed: Vec<(i64, TurnThought)> = Vec::new();

    for thought in thoughts {
        let Some(turn) = (match thought.at.checked_sub(1) {
            Some(last) => turns.get(last).copied().flatten(),
            None => carried,
        }) else {
            continue;
        };
        let before = match (steps.get(thought.at), ids.get(thought.at)) {
            (Some(step), Some(id))
                if !step.body.opens_turn() && !matches!(step.body, StepBody::Approval { .. }) =>
            {
                *id
            }
            _ => 0,
        };
        placed.push((
            turn,
            TurnThought {
                before,
                text: thought.text.clone(),
            },
        ));
    }

    let mut changed = false;
    let mut touched: Vec<i64> = gained.iter().map(|(turn, _)| *turn).collect();
    touched.extend(placed.iter().map(|(turn, _)| *turn));
    touched.sort_unstable();
    touched.dedup();

    for turn in touched {
        let first = gained.iter().find(|(t, _)| *t == turn).map(|(_, id)| *id);
        let kept: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT thoughts FROM turns WHERE message_id = $1 FOR UPDATE")
                .bind(turn)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(kept) = kept else {
            continue;
        };
        let mut list = read_thoughts(Some(kept));
        let before = list.clone();

        if let Some(first) = first {
            for thought in list.iter_mut().filter(|thought| thought.before == 0) {
                thought.before = first;
            }
        }

        list.extend(
            placed
                .iter()
                .filter(|(t, _)| *t == turn)
                .map(|(_, thought)| thought.clone()),
        );

        if list == before {
            continue;
        }

        sqlx::query("UPDATE turns SET thoughts = $2 WHERE message_id = $1")
            .bind(turn)
            .bind(thoughts_value(&list)?)
            .execute(&mut *tx)
            .await?;
        changed |= Some(turn) == carried;
    }

    Ok(changed)
}

/// Deletes `chat`'s pending approval cards and logs them gone.
pub(super) async fn drop_approvals(tx: &mut PgConnection, chat: Uuid) -> Result<Vec<Bumped>> {
    let gone: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM messages WHERE chat_id = $1 AND role = 'approval' RETURNING id",
    )
    .bind(chat)
    .fetch_all(&mut *tx)
    .await?;
    log_messages(tx, chat, &gone, UpdateOp::Deleted, Readers::Members).await
}

/// Updates turn `turn`: appends `reasoning`, sets the rest, and relogs its opening message.
pub(super) async fn patch_turn(
    tx: &mut PgConnection,
    chat: Uuid,
    turn: i64,
    patch: &TurnRecord,
) -> Result<Vec<Bumped>> {
    sqlx::query(
        "UPDATE turns SET model = CASE WHEN $2 = '' THEN model ELSE $2 END,
             auto_thinking = COALESCE($3::reasoning_level, auto_thinking),
             reasoning = CASE WHEN reasoning = '' THEN $4
                 WHEN $4 = '' THEN reasoning ELSE reasoning || E'\\n\\n' || $4 END,
             memory_score = COALESCE($5, memory_score)
         WHERE message_id = $1",
    )
    .bind(turn)
    .bind(pg_text(&patch.model))
    .bind(patch.auto_thinking.map(|level| level.to_string()))
    .bind(pg_text(&patch.reasoning))
    .bind(patch.memory_score)
    .execute(&mut *tx)
    .await?;
    log_messages(tx, chat, &[turn], UpdateOp::Message, Readers::Members).await
}

impl Store {
    /// Replaces what the saved step of call `call_id` in `chat` shows.
    pub(crate) async fn update_tool_result(
        &self,
        chat: Uuid,
        call_id: &str,
        output: &str,
        success: bool,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let updated: Vec<i64> = sqlx::query_scalar(
            "UPDATE tool_calls c SET output = $3, success = $4 FROM messages m
             WHERE m.id = c.message_id AND c.call_id = $2 AND m.id = (
                 SELECT l.id FROM messages l JOIN tool_calls t ON t.message_id = l.id
                 WHERE l.chat_id = $1 AND t.call_id = $2 ORDER BY l.id DESC LIMIT 1
             )
             RETURNING c.message_id",
        )
        .bind(chat)
        .bind(pg_text(call_id))
        .bind(pg_text(output))
        .bind(success)
        .fetch_all(&mut *tx)
        .await?;
        let bumped =
            log_messages(&mut tx, chat, &updated, UpdateOp::Message, Readers::Members).await?;
        tx.commit().await?;
        self.announce(&bumped);
        Ok(())
    }

    /// What the newest turn of `chat` ran with.
    pub(crate) async fn last_turn(&self, chat: Uuid) -> Result<Option<TurnRecord>> {
        let row = sqlx::query(
            "SELECT t.model, t.auto_thinking::text, t.reasoning, t.memory_score, t.thoughts,
                 t.read_shared
             FROM turns t JOIN messages m ON m.id = t.message_id
             WHERE m.chat_id = $1 ORDER BY m.id DESC LIMIT 1",
        )
        .bind(chat)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| {
            let thinking: Option<String> = row.try_get(1)?;
            Ok(TurnRecord {
                model: row.try_get(0)?,
                auto_thinking: thinking.and_then(|level| level.parse().ok()),
                reasoning: row.try_get(2)?,
                memory_score: row.try_get(3)?,
                thoughts: read_thoughts(row.try_get(4)?),
                read_shared: row.try_get(5)?,
            })
        })
        .transpose()
    }

    /// Tool step labels of `chat`, oldest first, unlabeled ones skipped; the caller checks access.
    pub(crate) async fn tool_labels(&self, chat: Uuid) -> Result<Vec<ToolLabel>> {
        let rows = sqlx::query(
            "SELECT c.call_id, c.description
             FROM tool_calls c JOIN messages m ON m.id = c.message_id
             WHERE m.chat_id = $1 AND c.description <> ''
             ORDER BY m.id",
        )
        .bind(chat)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(ToolLabel {
                    call_id: row.try_get(0)?,
                    description: row.try_get(1)?,
                })
            })
            .collect()
    }

    /// What each tool call of `chat` was called with, oldest first, calls
    /// saved without them skipped; the caller checks access.
    pub(crate) async fn tool_arguments(&self, chat: Uuid) -> Result<Vec<ToolArguments>> {
        let rows = sqlx::query(
            "SELECT c.call_id, c.arguments
             FROM tool_calls c JOIN messages m ON m.id = c.message_id
             WHERE m.chat_id = $1 AND c.arguments <> ''
             ORDER BY m.id",
        )
        .bind(chat)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(ToolArguments {
                    call_id: row.try_get(0)?,
                    arguments: row.try_get(1)?,
                })
            })
            .collect()
    }

    /// What the call of message `message` returned, in a session of `user`.
    pub(crate) async fn tool_output(&self, user: &UserKey, message: i64) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT t.output FROM tool_calls t
             JOIN messages m ON m.id = t.message_id
             JOIN chats c ON c.id = m.chat_id
             JOIN chat_members u ON u.chat_id = c.id
             WHERE m.id = $1 AND c.kind = 'session' AND u.user_id = $2",
        )
        .bind(message)
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Page by whole turns so tools and approvals stay with their reply.
    /// Only read bodies for revisions missing from the caller's snapshot.
    pub(crate) async fn session_page(&self, user: &str, req: SyncSession) -> Result<SessionPage> {
        let limit = req.turns.unwrap_or(PAGE_TURNS).clamp(1, PAGE_TURNS);

        let mut rows = sqlx::query(
            "WITH page AS (
                SELECT id FROM messages WHERE chat_id = $1 AND id < $2
                AND (turn_id = id OR turn_id IS NULL) ORDER BY id DESC LIMIT $4
             )
             SELECT p.id, COALESCE(max(u.update_id), 0), count(*), array_agg(m.id),
                 bool_or(m.copied AND m.post_signed IS NOT TRUE), COALESCE(bool_or(t.read_shared), FALSE)
             FROM page p JOIN messages m ON m.chat_id = $1 AND
                 (m.turn_id = p.id OR (m.turn_id IS NULL AND m.id = p.id))
             LEFT JOIN turns t ON t.message_id = m.id
             LEFT JOIN updates u ON u.user_id = $3 AND u.message_id = m.id
             GROUP BY p.id ORDER BY p.id DESC",
        )
        .bind(req.id)
        .bind(req.before.unwrap_or(i64::MAX))
        .bind(user)
        .bind(i64::from(limit) + 1)
        .fetch_all(&self.pool)
        .await?;
        let limit = usize::try_from(limit)?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let mut turns = Vec::new();
        let mut wanted = Vec::new();

        for row in rows.iter().rev() {
            let revision = TurnRevision {
                id: row.try_get(0)?,
                update_id: row.try_get(1)?,
                count: row.try_get(2)?,
            };
            let known = revision.update_id > 0
                && req.known.iter().any(|r| {
                    r.id == revision.id
                        && r.update_id == revision.update_id
                        && r.count == revision.count
                });

            if !known {
                wanted.extend(row.try_get::<Vec<i64>, _>(3)?);
            }

            turns.push(SyncedTurn {
                revision,
                entries: (!known).then(Vec::new),
                copied: row.try_get(4)?,
                read_shared: row.try_get(5)?,
            });
        }

        let mut groups = HashMap::<i64, Vec<StoredMessage>>::new();
        for message in self.messages_by_id(&wanted).await? {
            groups
                .entry(message.turn_id.unwrap_or(message.id))
                .or_default()
                .push(message);
        }

        for turn in &mut turns {
            if let Some(entries) = &mut turn.entries {
                let messages = groups
                    .get(&turn.revision.id)
                    .context("Turn removed during sync")?;
                anyhow::ensure!(
                    i64::try_from(messages.len())? == turn.revision.count,
                    "Turn changed during sync"
                );
                *entries = steps::history(messages, Detail::Full);
            }
        }

        Ok(SessionPage { turns, more })
    }

    /// The value of the first field `label` on the card `query_id` that waits in `chat`.
    pub(crate) async fn card_field(
        &self,
        chat: Uuid,
        query_id: &str,
        label: &str,
    ) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT f.value FROM approvals a
             JOIN messages m ON m.id = a.message_id
             JOIN approval_fields f ON f.message_id = a.message_id
             WHERE m.chat_id = $1 AND a.query_id = $2 AND f.label = $3
             ORDER BY m.id DESC, f.position LIMIT 1",
        )
        .bind(chat)
        .bind(query_id)
        .bind(label)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Every message of `chat` with pictures, oldest first; the caller checks access.
    pub async fn chat_messages(&self, chat: Uuid) -> Result<Vec<StoredMessage>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM {JOINS} WHERE m.chat_id = $1 ORDER BY m.id"
        ))
        .bind(chat)
        .fetch_all(&self.pool)
        .await?;
        self.complete(rows).await
    }

    /// At most `limit` messages of `chat` after `after`, oldest first, for the watchers to learn
    /// from: skips those before `since`, and copied ones, which teach nothing.
    pub async fn chat_messages_after(
        &self,
        chat: Uuid,
        after: i64,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<StoredMessage>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM {JOINS}
             WHERE m.chat_id = $1 AND m.id > $2 AND m.sent_at >= $3 AND NOT m.copied
             ORDER BY m.id LIMIT $4"
        ))
        .bind(chat)
        .bind(after)
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        self.complete(rows).await
    }

    /// The messages with `ids` that still exist, by id.
    pub(crate) async fn messages_by_id(&self, ids: &[i64]) -> Result<Vec<StoredMessage>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM {JOINS} WHERE m.id = ANY($1) ORDER BY m.id"
        ))
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        self.complete(rows).await
    }

    /// Reads `rows` and fills in approval fields and pictures.
    async fn complete(&self, rows: Vec<PgRow>) -> Result<Vec<StoredMessage>> {
        let mut messages = rows.iter().map(stored).collect::<Result<Vec<_>>>()?;
        let ids: Vec<i64> = messages.iter().map(|m| m.id).collect();

        if ids.is_empty() {
            return Ok(messages);
        }

        let mut fields: HashMap<i64, Vec<ApprovalField>> = HashMap::new();

        if messages
            .iter()
            .any(|m| matches!(m.body, StoredBody::Approval { .. }))
        {
            let rows = sqlx::query(
                "SELECT message_id, label, value, item, email::text FROM approval_fields
                 WHERE message_id = ANY($1) ORDER BY message_id, position",
            )
            .bind(&ids)
            .fetch_all(&self.pool)
            .await?;

            for row in rows {
                fields
                    .entry(row.try_get(0)?)
                    .or_default()
                    .push(ApprovalField {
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
        }

        let mut images: HashMap<i64, Vec<ImageRef>> = HashMap::new();
        let rows = sqlx::query(
            "SELECT message_id, id, mime, width, height FROM files
             WHERE message_id = ANY($1) AND NOT attached ORDER BY message_id, position",
        )
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;

        for row in rows {
            let width: i32 = row.try_get(3)?;
            let height: i32 = row.try_get(4)?;
            images.entry(row.try_get(0)?).or_default().push(ImageRef {
                id: row.try_get(1)?,
                mime: row.try_get(2)?,
                width: u32::try_from(width)?,
                height: u32::try_from(height)?,
            });
        }

        for message in &mut messages {
            if let StoredBody::Approval { approval, .. } = &mut message.body {
                approval.fields = fields.remove(&message.id).unwrap_or_default();
            }
            message.images = images.remove(&message.id).unwrap_or_default();
        }

        Ok(messages)
    }

    /// Saves `mentions` on `message_id` in `chat` and logs the update for synced clients.
    pub async fn save_mentions(
        &self,
        chat: Uuid,
        message_id: i64,
        mentions: &[Mention],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let updated =
            sqlx::query("UPDATE messages SET mentions = $3 WHERE id = $1 AND chat_id = $2")
                .bind(message_id)
                .bind(chat)
                .bind(mentions_value(mentions)?)
                .execute(&mut *tx)
                .await?;

        if updated.rows_affected() > 0 {
            log_messages(
                &mut tx,
                chat,
                &[message_id],
                UpdateOp::Message,
                Readers::Members,
            )
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_messages.rs"]
mod tests;
