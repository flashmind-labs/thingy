//! Token usage and cost per user, day, model and kind of turn, and per chat
//! and turn.

use super::Store;
use crate::{
    agent::metering::{CallUsage, Charge, ChatWork},
    protocol::UsageTotals,
};
use anyhow::Result;
use uuid::Uuid;

/// A chat's usage: its turns, its background work and its latest turn.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatUsage {
    pub turns: Option<UsageTotals>,
    pub background: Option<UsageTotals>,
    pub last_turn: Option<UsageTotals>,
}

/// `chat_usage` sums: calls, prompt, cached, cache writes, completion,
/// reasoning and cost.
type Sums = (i64, i64, i64, i64, i64, Option<i64>, f64);

const SUMS: &str = "COALESCE(sum(calls), 0)::bigint,
     COALESCE(sum(prompt_tokens), 0)::bigint, COALESCE(sum(cached_tokens), 0)::bigint,
     COALESCE(sum(cache_write_tokens), 0)::bigint, COALESCE(sum(completion_tokens), 0)::bigint,
     sum(reasoning_tokens)::bigint, COALESCE(sum(cost), 0)::float8";

impl Store {
    /// Adds one model call to the user's usage for today.
    pub(crate) async fn add_token_usage(&self, user: &str, call: &CallUsage) -> Result<()> {
        let usage = &call.tokens;
        sqlx::query(
            "INSERT INTO token_usage (user_id, day, model, agent, calls, prompt_tokens,
                 cached_tokens, cache_write_tokens, completion_tokens, cost)
             VALUES ($1, (now() AT TIME ZONE 'UTC')::date, $2, $3, 1, $4, $5, $6, $7, $8)
             ON CONFLICT (user_id, day, model, agent) DO UPDATE SET
                 calls = token_usage.calls + 1,
                 prompt_tokens = token_usage.prompt_tokens + excluded.prompt_tokens,
                 cached_tokens = token_usage.cached_tokens + excluded.cached_tokens,
                 cache_write_tokens = token_usage.cache_write_tokens + excluded.cache_write_tokens,
                 completion_tokens = token_usage.completion_tokens + excluded.completion_tokens,
                 cost = token_usage.cost + excluded.cost",
        )
        .bind(user)
        .bind(&call.model)
        // The `agent` column keeps its name; nothing writes a value now.
        .bind("")
        .bind(i64::from(usage.prompt_tokens))
        .bind(i64::from(usage.cache_read_tokens))
        .bind(i64::from(usage.cache_creation_tokens))
        .bind(i64::from(usage.completion_tokens))
        .bind(call.cost)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Adds one model call to the usage of the chat turn or chat upkeep in `charge`.
    pub(crate) async fn add_chat_usage(
        &self,
        user: &str,
        charge: &Charge,
        call: &CallUsage,
    ) -> Result<()> {
        let usage = &call.tokens;
        let run = match &charge.work {
            ChatWork::Turn(run) => run.as_str(),
            ChatWork::Background => "",
        };
        sqlx::query(
            "INSERT INTO chat_usage (user_id, chat_id, run_id, calls, prompt_tokens,
                 cached_tokens, cache_write_tokens, completion_tokens, reasoning_tokens, cost)
             VALUES ($1, $2, $3, 1, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (user_id, chat_id, run_id) DO UPDATE SET
                 calls = chat_usage.calls + 1,
                 prompt_tokens = chat_usage.prompt_tokens + excluded.prompt_tokens,
                 cached_tokens = chat_usage.cached_tokens + excluded.cached_tokens,
                 cache_write_tokens = chat_usage.cache_write_tokens + excluded.cache_write_tokens,
                 completion_tokens = chat_usage.completion_tokens + excluded.completion_tokens,
                 reasoning_tokens = COALESCE(chat_usage.reasoning_tokens + excluded.reasoning_tokens,
                     chat_usage.reasoning_tokens, excluded.reasoning_tokens),
                 cost = chat_usage.cost + excluded.cost",
        )
        .bind(user)
        .bind(charge.chat)
        .bind(run)
        .bind(i64::from(usage.prompt_tokens))
        .bind(i64::from(usage.cache_read_tokens))
        .bind(i64::from(usage.cache_creation_tokens))
        .bind(i64::from(usage.completion_tokens))
        .bind(reasoning_tokens(call))
        .bind(call.cost)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What `chat`'s work cost, whoever it was billed to.
    pub(crate) async fn chat_usage(&self, chat: Uuid) -> Result<ChatUsage> {
        let turns: Sums = sqlx::query_as(&format!(
            "SELECT {SUMS} FROM chat_usage WHERE chat_id = $1 AND run_id <> ''"
        ))
        .bind(chat)
        .fetch_one(&self.pool)
        .await?;
        let background: Sums = sqlx::query_as(&format!(
            "SELECT {SUMS} FROM chat_usage WHERE chat_id = $1 AND run_id = ''"
        ))
        .bind(chat)
        .fetch_one(&self.pool)
        .await?;
        // The latest turn, summed over whoever its calls were billed to.
        let last_turn: Sums = sqlx::query_as(&format!(
            "SELECT {SUMS} FROM chat_usage WHERE chat_id = $1 AND run_id = (
                 SELECT run_id FROM chat_usage WHERE chat_id = $1 AND run_id <> ''
                 ORDER BY created_at DESC, run_id DESC LIMIT 1)"
        ))
        .bind(chat)
        .fetch_one(&self.pool)
        .await?;

        Ok(ChatUsage {
            turns: totals(turns),
            background: totals(background),
            last_turn: totals(last_turn),
        })
    }
}

/// Output tokens spent reasoning; `None` for none, which is also what a
/// provider that does not report them gives.
fn reasoning_tokens(call: &CallUsage) -> Option<i64> {
    let tokens = call.tokens.reasoning_tokens;
    (tokens > 0).then(|| i64::from(tokens))
}

/// The sums as the app shows them; `None` for no call.
fn totals(
    (calls, prompt, cached, cache_write, completion, reasoning, cost): Sums,
) -> Option<UsageTotals> {
    let count = |n: i64| u64::try_from(n).unwrap_or_default();

    (calls > 0).then(|| UsageTotals {
        calls: u32::try_from(calls).unwrap_or(u32::MAX),
        input_tokens: count(prompt),
        output_tokens: count(completion),
        cached_tokens: count(cached),
        cache_write_tokens: count(cache_write),
        reasoning_tokens: reasoning.map(count),
        cost,
    })
}

#[cfg(test)]
#[path = "../tests/store_usage.rs"]
mod tests;
