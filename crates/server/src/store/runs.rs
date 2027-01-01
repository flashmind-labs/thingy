//! Agent runs: creating them once per request and saving how they ended.

use super::{
    Store,
    alerts::clear_alert,
    chat_picks::save_pick,
    chats::{SessionChat, drop_unsaved_session, ensure_session, touch},
    copied_chats::{Others, mark_turns},
    memories::save_turn_memories,
    messages::{
        Role, Step, StepBody, StepThought, TurnRecord, add_thoughts, drop_approvals, insert_steps,
        latest_turn, patch_turn,
    },
    pg_text,
    sessions::surface_chat,
    updates::{Bumped, Readers, UpdateOp, log_chat, log_messages},
};
use crate::{
    account::user::UserKey,
    protocol::{ChatPick, Run},
    routines::history::outlives_turns,
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::{
    core::{Conversation, ConversationEntry},
    types::ReasoningLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

pub enum CreateRun {
    Created(Run),
    Existing(Run),
    Conflict,
    /// Not started: the server is restarting and lets running turns end.
    Restarting,
}

/// A run to start.
#[derive(Debug, Clone, Copy)]
pub struct NewRun<'a> {
    /// Picked by the caller, so it can follow the run before anyone else sees it.
    pub id: Uuid,
    pub chat: Uuid,
    /// The app's id for it; a repeated one finds its run again.
    pub request: &'a str,
    pub message: &'a str,
    pub bot_id: Option<&'a str>,
}

/// What a finished run saves for its session.
pub struct FinishedTurn<'a> {
    /// IDs and content hashes of the memories shown during the run.
    pub memories: &'a [(String, [u8; 32])],
    /// What the model sees next turn.
    pub context: &'a Conversation,
    /// Prompt size of the run's last model call; `None` keeps the chat's count.
    pub prompt_tokens: Option<u32>,
    /// The turn's steps as apps show them; steps before the first opener carry on the latest turn.
    pub steps: &'a [Step],
    /// Whether saving this turn bumps `chats.updated_at`; false for quiet routine runs.
    pub bump: bool,
    /// Added to the carried-on turn: its reasoning and a resumed turn's memory score.
    pub carried: TurnRecord,
    /// The reasoning in pieces, placed among `steps`.
    pub thoughts: &'a [StepThought],
}

/// What `Store::finish` saved of a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTurn {
    /// The session's new `updated_at`.
    pub updated_at: DateTime<Utc>,
    /// The message the saved steps opened their turn with, if they did.
    pub opened: Option<i64>,
    /// The message that opened the steps' turn: `opened`, or the carried-on turn.
    pub turn: Option<i64>,
    /// Every message of the user the steps saved, by when it was sent.
    pub prompts: Vec<(DateTime<Utc>, i64)>,
}

/// How an agent run ended.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr, strum::AsRefStr, strum::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum RunStatus {
    Completed,
    Cancelled,
    /// Cut short by the server shutting down, as on a deploy.
    Interrupted,
    TimedOut,
    Stalled,
    Looped,
    Failed,
    /// Ended on a tool call that waits for the user's OK.
    Waiting,
}

/// What a running turn has added to its chat so far, saved at each step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunCheckpoint {
    /// When the turn began: its steps are the entries from then on.
    pub started: DateTime<Utc>,
    /// The model the turn runs on.
    pub model: String,
    /// The turn compacted the chat, so `entries` are the whole context
    /// rather than what the turn added to it.
    pub whole: bool,
    /// The thinking the turn was sent with, when it said.
    #[serde(default)]
    pub thinking: Option<ReasoningLevel>,
    /// Pictures, files or a page came with the turn's messages; `entries`
    /// are without them.
    #[serde(default)]
    pub attachments_left_out: bool,
    pub entries: Vec<ConversationEntry>,
    /// The agents the turn spawned.
    #[serde(default)]
    pub subagents: Vec<SubagentCheckpoint>,
}

/// One agent of a running turn, as it stood at a checkpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubagentCheckpoint {
    /// The `spawn_agent` call that started it, which is also its id.
    pub call_id: String,
    pub title: String,
    pub task: String,
    /// The name of the model it runs on.
    pub model: String,
    /// The turn no longer waits in its call, so its result comes as a notice.
    pub detached: bool,
    /// Its summary, or why it failed; `None` while it works.
    pub finished: Option<Result<String, String>>,
    /// What the chat shows of it.
    pub record: Value,
    /// Its own conversation, up to its latest finished step.
    pub entries: Vec<ConversationEntry>,
}

/// A run the last server left running: it died before saving the turn.
#[derive(Debug, Clone)]
pub struct Stranded {
    pub run: Run,
    pub user: String,
    /// The prompt as shown in the chat, and when it was sent.
    pub prompt: Option<(String, DateTime<Utc>)>,
    /// A chat turn, which is picked up again, not a routine's or an event's.
    pub chat_turn: bool,
    /// The turn's last checkpoint, if it reached one.
    pub checkpoint: Option<RunCheckpoint>,
}

/// How many times in a row a turn is picked up after restarts, so one that
/// takes the server down with it does not do so forever.
const MAX_PICKUPS: i32 = 3;

/// A run a server restart cut off, to be picked up again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutOff {
    pub run: String,
    pub user: String,
    pub chat: Uuid,
    /// What the run was started with.
    pub message: String,
}

fn run(row: &PgRow) -> Result<Run> {
    Ok(Run {
        id: row.try_get(0)?,
        session_id: row.try_get::<Uuid, _>(1)?.to_string(),
        status: row.try_get(2)?,
        scheduled: None,
    })
}

/// Selects what [`run_with_scheduled`] reads, up to the `WHERE`.
const SELECT_RUN: &str = "SELECT r.id, r.chat_id, r.status,
        CASE WHEN m.role = 'scheduled' THEN m.content END
     FROM runs r LEFT JOIN messages m ON m.id = r.prompt_id";

fn run_with_scheduled(row: &PgRow) -> Result<Run> {
    Ok(Run {
        scheduled: row.try_get(3)?,
        ..run(row)?
    })
}

/// How a routine's run shows in its chat, and what it starts with.
#[derive(Debug, Clone, Copy)]
pub struct Separator<'a> {
    pub label: &'a str,
    /// Its task can repeat text that another person shared.
    pub read_shared: bool,
}

/// The temporary opening row a run shows in the chat while it runs, until `finish` replaces it.
enum RunOpener<'a> {
    /// It carries on from the saved context: a card's answer, or a pick-up.
    None,
    /// An event started it, so nothing shows and an alert stays one.
    Event,
    Prompt {
        text: &'a str,
        /// Kept for a chat this prompt begins.
        pick: &'a ChatPick,
    },
    Scheduled(Separator<'a>),
}

impl Store {
    // Called once before accepting requests. A server restart never silently repeats tools.
    pub async fn recover(&self) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let rows = sqlx::query(
            "UPDATE runs SET status='interrupted' WHERE status='running' RETURNING chat_id, prompt_id",
        )
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE cron_runs SET status='interrupted', finished_at=now(),
                 note=CASE WHEN note = '' THEN 'Interrupted by server restart' ELSE note END
             WHERE status='running'",
        )
        .execute(&mut *tx)
        .await?;
        // Their turns were never saved, so the prompts shown meanwhile go too.
        let mut bumped = Vec::new();

        for row in rows {
            if let Some(prompt) = row.try_get::<Option<i64>, _>(1)? {
                let dropped = drop_prompt(&mut tx, row.try_get(0)?, prompt).await?;
                bumped.extend(dropped.bumped);
            }
        }

        tx.commit().await?;
        self.announce(&bumped);
        Ok(())
    }

    /// Marks chat turn `run`, just ended interrupted with its turn saved, to be
    /// picked up when the server starts again. `reset` starts its count of
    /// pickups in a row over. Returns whether it will be: a routine's or an
    /// event's run is not, nor one already picked up [`MAX_PICKUPS`] times.
    pub(crate) async fn mark_cut_off(
        &self,
        user: &UserKey,
        run: &Run,
        reset: bool,
    ) -> Result<bool> {
        let marked = sqlx::query(
            "UPDATE runs SET resume_after = now(),
                 pickups = CASE WHEN $3 THEN 0 ELSE pickups END
             WHERE id = $1 AND user_id = $2 AND status = 'interrupted'
               AND pickups IS NOT NULL AND ($3 OR pickups < $4)",
        )
        .bind(&run.id)
        .bind(user.as_ref())
        .bind(reset)
        .bind(MAX_PICKUPS)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(marked > 0)
    }

    /// The runs waiting to be picked up, oldest first. A chat that went on
    /// since is not picked up again.
    pub(crate) async fn cut_off(&self) -> Result<Vec<CutOff>> {
        sqlx::query(
            "UPDATE runs r SET resume_after = NULL
             WHERE r.resume_after IS NOT NULL
               AND EXISTS (SELECT 1 FROM runs l WHERE l.chat_id = r.chat_id AND l.seq > r.seq)",
        )
        .execute(&self.pool)
        .await?;
        let rows = sqlx::query(
            "SELECT id, user_id, chat_id, message FROM runs
             WHERE status = 'interrupted' AND resume_after IS NOT NULL ORDER BY seq",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(CutOff {
                    run: row.try_get(0)?,
                    user: row.try_get(1)?,
                    chat: row.try_get(2)?,
                    message: row.try_get(3)?,
                })
            })
            .collect()
    }

    /// Records that `by` picked up `cut`, so it is not picked up again, and
    /// counts it in a row with the pickups before it.
    pub(crate) async fn picked_up(&self, cut: &CutOff, by: &Run) -> Result<()> {
        sqlx::query(
            "WITH cut AS (
                 UPDATE runs SET resume_after = NULL WHERE id = $1 RETURNING pickups
             )
             UPDATE runs SET pickups = COALESCE(cut.pickups, 0) + 1 FROM cut WHERE runs.id = $2",
        )
        .bind(&cut.run)
        .bind(&by.id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The runs the last server left running, oldest first.
    pub(crate) async fn stranded(&self) -> Result<Vec<Stranded>> {
        let rows = sqlx::query(
            "SELECT r.id, r.chat_id, r.status, r.user_id, r.checkpoint, m.content, m.sent_at,
                 r.pickups IS NOT NULL
             FROM runs r LEFT JOIN messages m ON m.id = r.prompt_id AND m.role = 'user'
             WHERE r.status = 'running' ORDER BY r.seq",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let checkpoint: Option<String> = row.try_get(4)?;
                let content: Option<String> = row.try_get(5)?;
                let sent_at: Option<DateTime<Utc>> = row.try_get(6)?;
                Ok(Stranded {
                    run: run(row)?,
                    user: row.try_get(3)?,
                    prompt: content.zip(sent_at),
                    chat_turn: row.try_get(7)?,
                    checkpoint: checkpoint
                        .map(|raw| serde_json::from_str(&raw))
                        .transpose()?,
                })
            })
            .collect()
    }

    /// Saves what running `run` has added to its chat so far, over the last checkpoint.
    pub(crate) async fn save_checkpoint(
        &self,
        user: &UserKey,
        run: &Run,
        checkpoint: &str,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE runs SET checkpoint = $1 WHERE id = $2 AND user_id = $3 AND status = 'running'",
        )
        .bind(pg_text(checkpoint))
        .bind(&run.id)
        .bind(user.as_ref())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Keeps the agents of `run`, which a restart is cutting off, for the run that picks it up.
    pub(crate) async fn save_subagents(
        &self,
        user: &UserKey,
        run: &Run,
        subagents: &[SubagentCheckpoint],
    ) -> Result<()> {
        sqlx::query("UPDATE runs SET subagents = $1 WHERE id = $2 AND user_id = $3")
            .bind(pg_text(&serde_json::to_string(subagents)?))
            .bind(&run.id)
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Takes over for `run` the agents of the run before it in its chat, and returns them.
    /// `run` keeps them until it ends, so another restart does not lose them.
    pub(crate) async fn claim_subagents(
        &self,
        user: &UserKey,
        run: &Run,
    ) -> Result<Vec<SubagentCheckpoint>> {
        let raw: Option<String> = sqlx::query_scalar(
            "UPDATE runs r SET subagents = (
                 SELECT p.subagents FROM runs p
                 WHERE p.chat_id = r.chat_id AND p.seq < r.seq ORDER BY p.seq DESC LIMIT 1
             )
             WHERE r.id = $1 AND r.user_id = $2 RETURNING r.subagents",
        )
        .bind(&run.id)
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?
        .flatten();
        Ok(raw
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?
            .unwrap_or_default())
    }

    /// The run going on in session `chat`, if any.
    pub(crate) async fn active_run(&self, user: &UserKey, chat: Uuid) -> Result<Option<Run>> {
        let row = sqlx::query(&format!(
            "{SELECT_RUN} WHERE r.user_id = $1 AND r.chat_id = $2 AND r.status = 'running'"
        ))
        .bind(user.as_ref())
        .bind(chat)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(run_with_scheduled).transpose()
    }

    /// The runs going on in any of `user`'s sessions, oldest first.
    pub(crate) async fn active_runs(&self, user: &UserKey) -> Result<Vec<Run>> {
        let rows = sqlx::query(&format!(
            "{SELECT_RUN} WHERE r.user_id = $1 AND r.status = 'running' ORDER BY r.seq"
        ))
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(run_with_scheduled).collect()
    }

    /// Starts a run in session `chat`, creating it on first run; conflict if not the user's or busy.
    pub(crate) async fn create_run(
        &self,
        user: &UserKey,
        chat: Uuid,
        request: &str,
        message: &str,
    ) -> Result<CreateRun> {
        let new = NewRun {
            id: Uuid::new_v4(),
            chat,
            request,
            message,
            bot_id: None,
        };
        self.create_run_for_bot(user, new).await
    }

    /// Starts `new`, attaching its bot to a new (or unassigned) chat when owned by `user`.
    pub(crate) async fn create_run_for_bot(
        &self,
        user: &UserKey,
        new: NewRun<'_>,
    ) -> Result<CreateRun> {
        self.start_run(user, new, RunOpener::None).await
    }

    /// Starts `new`, a run an event woke, as `create_run_for_bot` does.
    pub(crate) async fn create_event_run_for_bot(
        &self,
        user: &UserKey,
        new: NewRun<'_>,
    ) -> Result<CreateRun> {
        self.start_run(user, new, RunOpener::Event).await
    }

    /// Starts `new`, a prompt run, as `create_run_for_bot` does.
    /// The prompt shows in the chat in the same transaction, before any model call. A chat it
    /// begins keeps `pick`.
    pub(crate) async fn create_prompt_run_for_bot(
        &self,
        user: &UserKey,
        new: NewRun<'_>,
        pick: &ChatPick,
    ) -> Result<CreateRun> {
        let text = new.message;
        self.start_run(user, new, RunOpener::Prompt { text, pick })
            .await
    }

    /// Starts `new`, a routine run, showing its separator in the chat right away.
    pub(crate) async fn create_scheduled_run_for_bot(
        &self,
        user: &UserKey,
        new: NewRun<'_>,
        separator: Separator<'_>,
    ) -> Result<CreateRun> {
        self.start_run(user, new, RunOpener::Scheduled(separator))
            .await
    }

    async fn start_run(
        &self,
        user: &UserKey,
        new: NewRun<'_>,
        opener: RunOpener<'_>,
    ) -> Result<CreateRun> {
        let NewRun {
            id,
            chat,
            request,
            message,
            bot_id,
        } = new;
        let user = user.as_ref();

        if let Some(found) = self
            .run_for_request(user, chat, request, Some(message))
            .await?
        {
            return Ok(found);
        }

        let mut tx = self.pool.begin().await?;
        let session = ensure_session(&mut tx, user, chat).await?;

        if session == SessionChat::Taken {
            tx.rollback().await?;
            return Ok(CreateRun::Conflict);
        }

        if session == SessionChat::New
            && let RunOpener::Prompt { pick, .. } = opener
        {
            save_pick(&mut tx, user, chat, pick).await?;
        }

        // Bind a bot owned by the user when creating a chat or waking an unassigned one.
        let mut bot_bound = false;

        if let Some(bot) = bot_id {
            let updated = sqlx::query(
                "UPDATE chats SET bot_id = $2
                 WHERE id = $1 AND bot_id IS NULL
                   AND EXISTS (SELECT 1 FROM bots WHERE id = $2 AND user_id = $3)",
            )
            .bind(chat)
            .bind(bot)
            .bind(user)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            bot_bound = updated > 0;
        }

        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE chat_id=$1 AND status='running')",
        )
        .bind(chat)
        .fetch_one(&mut *tx)
        .await?;

        if busy {
            tx.rollback().await?;
            return Ok(CreateRun::Conflict);
        }

        let run = Run {
            id: id.to_string(),
            session_id: chat.to_string(),
            status: "running".into(),
            scheduled: match opener {
                RunOpener::Scheduled(separator) => Some(separator.label.to_owned()),
                RunOpener::None | RunOpener::Event | RunOpener::Prompt { .. } => None,
            },
        };
        // A concurrent run for the same request or session wins the race
        // through the unique indexes; this one then reports what it lost to.
        let inserted = sqlx::query(
            "INSERT INTO runs (id, user_id, chat_id, request_id, message, status, pickups,
                 read_shared, routine_work, outside)
             VALUES ($1, $2, $3, $4, $5, 'running', $6, $8,
                 (SELECT routine_work FROM sessions WHERE $7 AND chat_id = $3),
                 (SELECT outside FROM sessions WHERE $7 AND chat_id = $3))
             ON CONFLICT DO NOTHING",
        )
        .bind(&run.id)
        .bind(user)
        .bind(chat)
        .bind(request)
        .bind(pg_text(message))
        .bind(matches!(opener, RunOpener::Prompt { .. } | RunOpener::None).then_some(0))
        .bind(matches!(opener, RunOpener::None))
        .bind(matches!(opener, RunOpener::Scheduled(separator) if separator.read_shared))
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if inserted == 0 {
            tx.commit().await?;
            return Ok(self
                .run_for_request(user, chat, request, Some(message))
                .await?
                .unwrap_or(CreateRun::Conflict));
        }

        // Writing in a chat reads it, and brings an archived chat back to the
        // lists. Background runs wait until they finish with something to show.
        let restored = matches!(opener, RunOpener::Prompt { .. })
            && sqlx::query(
                "UPDATE chat_members SET unread = FALSE, archived = FALSE
                 WHERE chat_id = $1 AND user_id = $2 AND (unread OR archived)",
            )
            .bind(chat)
            .bind(user)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0;
        // A new session shows up in the user's list right away, titled by
        // this first message.
        let mut bumped = if session == SessionChat::New || bot_bound || restored {
            log_chat(&mut tx, chat, UpdateOp::Chat, Readers::User(user)).await?
        } else {
            Vec::new()
        };

        // Every device shows the prompt or routine separator until the turn replaces it.
        match opener {
            RunOpener::None | RunOpener::Event => {}
            RunOpener::Prompt { text, .. } => {
                bumped.extend(show_opener(&mut tx, Some(user), &run, Role::User, text).await?);
            }
            RunOpener::Scheduled(Separator { label, .. }) => {
                bumped.extend(show_opener(&mut tx, None, &run, Role::Scheduled, label).await?);
            }
        }

        // A reply in an alert makes it a normal chat.
        if session == SessionChat::Owned && !matches!(opener, RunOpener::Event) {
            clear_alert(&mut tx, chat).await?;
        }

        tx.commit().await?;
        self.announce(&bumped);
        Ok(CreateRun::Created(run))
    }

    /// The run already made for `request`, or a conflict if the id was reused; `message: None` checks only the chat.
    pub(crate) async fn run_for_request(
        &self,
        user: &str,
        chat: Uuid,
        request: &str,
        message: Option<&str>,
    ) -> Result<Option<CreateRun>> {
        let row = sqlx::query(
            "SELECT id, chat_id, status, message FROM runs WHERE user_id=$1 AND request_id=$2",
        )
        .bind(user)
        .bind(request)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let original: String = row.try_get(3)?;
        let same = row.try_get::<Uuid, _>(1)? == chat
            && message.is_none_or(|m| original == pg_text(m).as_ref());
        let run = run(&row)?;
        Ok(Some(if same {
            CreateRun::Existing(run)
        } else {
            CreateRun::Conflict
        }))
    }

    pub(crate) async fn run(&self, user: &UserKey, id: &str) -> Result<Option<Run>> {
        let row = sqlx::query(&format!("{SELECT_RUN} WHERE r.user_id = $1 AND r.id = $2"))
            .bind(user.as_ref())
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(run_with_scheduled).transpose()
    }

    /// Ends `run` with `status`, saving `turn` if any; `None` when nothing was saved.
    pub(crate) async fn finish(
        &self,
        user: &UserKey,
        run: &Run,
        turn: Option<FinishedTurn<'_>>,
        status: RunStatus,
    ) -> Result<Option<SavedTurn>> {
        let chat = Uuid::parse_str(&run.session_id)?;
        let mut tx = self.pool.begin().await?;
        let mut saved = None;
        let mut bumped = Vec::new();
        // The prompt shown while it ran gives way to the turn, or to nothing.
        let prompt: Option<i64> =
            sqlx::query_scalar("SELECT prompt_id FROM runs WHERE id = $1 AND user_id = $2")
                .bind(&run.id)
                .bind(user.as_ref())
                .fetch_optional(&mut *tx)
                .await?
                .flatten();
        let mut was_user_prompt = false;

        // A quiet routine run or a stop by the user is nothing new to read. Logged
        // before the turn, so a client still gets the chat ahead of its messages.
        let replied = turn
            .as_ref()
            .is_some_and(|turn| turn.bump && !turn.steps.is_empty());

        if replied && status != RunStatus::Cancelled {
            bumped.extend(surface_chat(&mut tx, chat, user.as_ref()).await?);
        }

        if let Some(prompt) = prompt {
            let dropped = drop_prompt(&mut tx, chat, prompt).await?;
            bumped.extend(dropped.bumped);
            was_user_prompt = dropped.was_user;

            if turn.is_none() && was_user_prompt {
                touch(&mut tx, chat).await?;
            }
        }

        if let Some(turn) = turn {
            sqlx::query(
                "INSERT INTO sessions (chat_id, context, context_tokens, routine_work, outside)
                 VALUES ($1, $2, COALESCE($3, 0),
                     (SELECT routine_work FROM runs WHERE id = $4),
                     (SELECT outside FROM runs WHERE id = $4))
                 ON CONFLICT (chat_id) DO UPDATE SET context=excluded.context,
                     context_tokens=COALESCE($3, sessions.context_tokens),
                     routine_work=excluded.routine_work,
                     outside=excluded.outside",
            )
            .bind(chat)
            .bind(serde_json::to_string(turn.context)?)
            .bind(turn.prompt_tokens.map(i64::from))
            .bind(&run.id)
            .execute(&mut *tx)
            .await?;
            // Whatever the turn did answered or skipped the cards still
            // asking; a turn that shows nothing did neither.
            if !turn.steps.is_empty() {
                bumped.extend(drop_approvals(&mut tx, chat).await?);
            }

            let opens = turn
                .steps
                .first()
                .is_some_and(|step| step.body.opens_turn());
            let carried = if opens {
                None
            } else {
                latest_turn(&mut tx, chat).await?
            };
            let ids = insert_steps(&mut tx, chat, user.as_ref(), turn.steps, carried).await?;
            let opened = turn
                .steps
                .iter()
                .zip(&ids)
                .find(|(step, _)| step.body.opens_turn())
                .map(|(_, id)| *id);
            if let Some(message) = opened.or(carried)
                && !turn.memories.is_empty()
            {
                save_turn_memories(&mut tx, message, turn.memories).await?;
            }

            let prompts = turn
                .steps
                .iter()
                .zip(&ids)
                .filter(|(step, _)| matches!(step.body, StepBody::User { .. }))
                .map(|(step, id)| (step.sent_at, *id))
                .collect();
            let openers = turn.steps.iter().zip(&ids);
            let openers = openers.filter(|(step, _)| step.body.opens_turn());
            let mut turns: Vec<i64> = openers.map(|(_, id)| *id).collect();
            // It gained steps, which can hold what this run read.
            turns.extend(carried.filter(|_| !turn.steps.is_empty()));
            let outlives = outlives_turns(turn.context);
            let newly_marked =
                mark_turns(&mut tx, run, chat, outlives, &turns, Others::Shared).await?;
            mark_turns(&mut tx, run, chat, outlives, &turns, Others::Outside).await?;
            let thought = add_thoughts(&mut tx, turn.steps, &ids, carried, turn.thoughts).await?;
            bumped.extend(
                log_messages(&mut tx, chat, &ids, UpdateOp::Message, Readers::Members).await?,
            );

            if let Some(carried) = carried
                && (thought
                    || newly_marked.contains(&carried)
                    || turn.carried != TurnRecord::default())
            {
                bumped.extend(patch_turn(&mut tx, chat, carried, &turn.carried).await?);
            }
            // Quiet routine runs keep their separator and output in the chat
            // without bumping the chat to the top of the list.
            if (turn.bump && !turn.steps.is_empty()) || was_user_prompt {
                touch(&mut tx, chat).await?;
            }

            let updated_at: DateTime<Utc> =
                sqlx::query_scalar("SELECT updated_at FROM chats WHERE id = $1")
                    .bind(chat)
                    .fetch_one(&mut *tx)
                    .await?;
            saved = Some(SavedTurn {
                updated_at,
                opened,
                turn: opened.or(carried),
                prompts,
            });
        }

        // A run that left nothing in its chat gives later runs nothing from outside.
        sqlx::query(
            "UPDATE runs SET status=$1, checkpoint=NULL, outside=CASE WHEN $4 THEN outside END,
                 subagents=CASE WHEN $1='interrupted' THEN subagents END
             WHERE id=$2 AND user_id=$3",
        )
        .bind(status.as_ref())
        .bind(&run.id)
        .bind(user.as_ref())
        .bind(saved.is_some())
        .execute(&mut *tx)
        .await?;

        // A turn that ended any other way leaves no agents to resume.
        if status != RunStatus::Interrupted {
            sqlx::query(
                "UPDATE runs SET subagents = NULL WHERE chat_id = $1 AND subagents IS NOT NULL",
            )
            .bind(chat)
            .execute(&mut *tx)
            .await?;
        }

        // A first run that failed or was stopped takes its chat along. A
        // completed one that showed nothing, like a quiet routine's, is left
        // to its caller, and one a restart cut off is sent again.
        let mut files = Vec::new();

        if saved.is_none()
            && matches!(status, RunStatus::Failed | RunStatus::Cancelled)
            && let Some(gone) = drop_unsaved_session(&mut tx, chat).await?
        {
            bumped.extend(gone.bumped);
            files = gone.files;
        }

        tx.commit().await?;
        self.announce(&bumped);

        if !files.is_empty() {
            self.blobs.delete(&files).await?;
        }

        Ok(saved)
    }
}

/// Adds the opening message (user prompt or routine separator) of just-created `run`
/// to its chat and logs it.
async fn show_opener(
    tx: &mut PgConnection,
    author: Option<&str>,
    run: &Run,
    role: Role,
    content: &str,
) -> Result<Vec<Bumped>> {
    let chat = Uuid::parse_str(&run.session_id)?;
    let id: i64 = sqlx::query_scalar(
        "WITH next AS (SELECT nextval(pg_get_serial_sequence('messages', 'id')) AS id)
         INSERT INTO messages (id, chat_id, role, turn_id, author_id, content, sent_at)
         SELECT id, $1, $2::message_role, id, $3, $4, now() FROM next RETURNING id",
    )
    .bind(chat)
    .bind(role.as_ref())
    .bind(author)
    .bind(pg_text(content))
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE runs SET prompt_id = $1 WHERE id = $2")
        .bind(id)
        .bind(&run.id)
        .execute(&mut *tx)
        .await?;

    if role == Role::User {
        touch(tx, chat).await?;
    }

    log_messages(tx, chat, &[id], UpdateOp::Message, Readers::Members).await
}

struct DroppedOpener {
    bumped: Vec<Bumped>,
    was_user: bool,
}

/// Deletes the opening message `prompt` of `chat` and logs it gone.
async fn drop_prompt(tx: &mut PgConnection, chat: Uuid, prompt: i64) -> Result<DroppedOpener> {
    let rows = sqlx::query("DELETE FROM messages WHERE id = $1 RETURNING id, role::text")
        .bind(prompt)
        .fetch_all(&mut *tx)
        .await?;
    let mut gone = Vec::with_capacity(rows.len());
    let mut was_user = false;

    for row in rows {
        gone.push(row.try_get::<i64, _>(0)?);
        if row.try_get::<String, _>(1)? == Role::User.as_ref() {
            was_user = true;
        }
    }

    let bumped = log_messages(tx, chat, &gone, UpdateOp::Deleted, Readers::Members).await?;
    Ok(DroppedOpener { bumped, was_user })
}
