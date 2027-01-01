//! Token usage and cost per user, day, model and kind of turn, and per chat
//! and turn.

use super::{Store, chats::SESSION_TITLE};
use crate::{
    agent::metering::{CallUsage, Charge},
    memory::memories::embeddings,
    protocol::{
        AgentMetrics, AgentName, AgentUsage, GetUsageBreakdown, HostCalls, ModelServed, ModelUse,
        UsageBreakdown, UsageGroup, UsageRow, UsageSubject, UsageTotals,
    },
};
use anyhow::{Context, Result};
use serde::{Deserialize, de::value::StringDeserializer};
use sqlx::{FromRow, Row, postgres::PgRow};
use std::collections::HashMap;
use uuid::Uuid;

/// Tracked ChatGPT plan usage (`openai:*` models) in Thingy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatGptUsageSummary {
    pub tokens_today: u64,
    pub tokens_week: u64,
    pub calls_today: u32,
    pub calls_week: u32,
}

/// A chat's usage: its turns, its background work and its latest turn.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatUsage {
    pub turns: Option<UsageTotals>,
    pub background: Option<UsageTotals>,
    pub last_turn: Option<UsageTotals>,
    /// The providers that served the latest turn's calls, first served first.
    pub served_by: Vec<String>,
    /// The providers that served its background work, first served first.
    pub background_served_by: Vec<String>,
}

/// `chat_usage` sums: calls, prompt, cached, cache writes, completion,
/// reasoning and cost.
type Sums = (i64, i64, i64, i64, i64, Option<i64>, f64);

const SUMS: &str = "COALESCE(sum(calls), 0)::bigint,
     COALESCE(sum(prompt_tokens), 0)::bigint, COALESCE(sum(cached_tokens), 0)::bigint,
     COALESCE(sum(cache_write_tokens), 0)::bigint, COALESCE(sum(completion_tokens), 0)::bigint,
     sum(reasoning_tokens)::bigint, COALESCE(sum(cost), 0)::float8";

/// Rows a breakdown keeps apart; the smaller ones are summed.
const MAX_BREAKDOWN_ROWS: usize = 100;

/// The calls of user $1 since the first of the times $2, each with the agent, model, provider and
/// chat it is shown under. $3 is the embedding models, whose calls outside an agent's work are
/// kept as `other`, or as nothing from before agents were recorded. A plan's replies name no
/// provider, so its `openai:` and `grok:` models do.
const CALLS: &str = "WITH calls AS (
         SELECT CASE WHEN COALESCE(agent, 'other') = 'other'
                     AND regexp_replace(model, '^openrouter:', '') = ANY($3) THEN 'embeddings'
                 ELSE agent END AS agent,
             CASE WHEN agent IS NULL THEN job END AS job,
             regexp_replace(model, '^openrouter:', '') AS model,
             COALESCE(provider, CASE WHEN model LIKE 'openai:%' THEN 'ChatGPT'
                 WHEN model LIKE 'grok:%' THEN 'Grok' END) AS provider,
             chat_id,
             width_bucket((EXTRACT(EPOCH FROM created_at) * 1000)::bigint, $2::bigint[]) AS span,
             prompt_tokens, cached_tokens, completion_tokens, cost
         FROM model_calls
         WHERE user_id = $1 AND created_at >= to_timestamp(($2::bigint[])[1] / 1000.0)
             AND ($4::bigint IS NULL OR created_at < to_timestamp($4 / 1000.0))
     )";

/// One key's calls in one time span, as `usage_breakdown` reads them.
struct SpanUse {
    key: Option<String>,
    job: Option<String>,
    /// The time span, from 1.
    span: i32,
    sums: Sums,
}

impl FromRow<'_, PgRow> for SpanUse {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            key: row.try_get("key")?,
            job: row.try_get("job")?,
            span: row.try_get("span")?,
            sums: (
                row.try_get("calls")?,
                row.try_get("prompt")?,
                row.try_get("cached")?,
                0,
                row.try_get("completion")?,
                None,
                row.try_get("cost")?,
            ),
        })
    }
}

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

    /// Keeps one model call with the model and the provider that served it.
    pub(crate) async fn add_model_call(&self, user: &str, call: &CallUsage) -> Result<()> {
        let usage = &call.tokens;
        let (chat, run) = match &call.charge {
            Some(charge) => (Some(charge.chat), Some(charge.work.run_id())),
            None => (None, None),
        };
        sqlx::query(
            "INSERT INTO model_calls (user_id, chat_id, run_id, model, response_model, provider,
                 prompt_tokens, completion_tokens, cost, job, agent, cached_tokens)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(user)
        .bind(chat)
        .bind(run)
        .bind(&call.model)
        .bind(usage.response_model.as_deref())
        .bind(usage.provider.as_deref())
        .bind(i64::from(usage.prompt_tokens))
        .bind(i64::from(usage.completion_tokens))
        .bind(call.cost)
        .bind(call.job.map(Into::<&'static str>::into))
        .bind(Into::<&'static str>::into(
            call.agent.unwrap_or(AgentName::Other),
        ))
        .bind(i64::from(usage.cache_read_tokens))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What each agent used for `user` over the last 24 hours, 7 days and 30 days.
    pub(crate) async fn agent_metrics(&self, user: &str) -> Result<AgentMetrics> {
        Ok(AgentMetrics {
            day: self.agent_usage(user, 24).await?,
            week: self.agent_usage(user, 7 * 24).await?,
            month: self.agent_usage(user, 30 * 24).await?,
        })
    }

    /// The last `hours` of `user`'s calls, the costliest agent first. Calls
    /// with no agent recorded are summed by job.
    async fn agent_usage(&self, user: &str, hours: i32) -> Result<Vec<AgentUsage>> {
        type Row = (Option<String>, Option<String>, i64, i64, i64, i64, f64);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT agent, CASE WHEN agent IS NULL THEN job END AS old_job, count(*)::bigint,
                 COALESCE(sum(prompt_tokens), 0)::bigint, COALESCE(sum(cached_tokens), 0)::bigint,
                 COALESCE(sum(completion_tokens), 0)::bigint, COALESCE(sum(cost), 0)::float8
             FROM model_calls
             WHERE user_id = $1 AND created_at > now() - make_interval(hours => $2)
             GROUP BY agent, old_job
             ORDER BY 7 DESC, 4 DESC, agent, old_job",
        )
        .bind(user)
        .bind(hours)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .filter_map(|(agent, job, calls, prompt, cached, completion, cost)| {
                Some(AgentUsage {
                    agent: agent.map(|name| name.parse().unwrap_or(AgentName::Unknown)),
                    job: job.map(job_named),
                    totals: totals((calls, prompt, cached, 0, completion, None, cost))?,
                })
            })
            .collect())
    }

    /// `user`'s calls from the first of `asked.starts` to `asked.until`, as `asked` groups and filters them.
    pub(crate) async fn usage_breakdown(
        &self,
        user: &str,
        asked: &GetUsageBreakdown,
    ) -> Result<UsageBreakdown> {
        let embedding_models: Vec<&str> = embeddings::MODELS.iter().map(|model| model.id).collect();
        let (key, job) = match asked.by {
            UsageGroup::Agent => ("agent", "job"),
            UsageGroup::Model => ("model", "NULL::text"),
            UsageGroup::Provider => ("provider", "NULL::text"),
            UsageGroup::Chat => ("found.id::text", "NULL::text"),
        };
        // Only a chat the user still has may be named.
        let chats = match asked.by {
            UsageGroup::Chat => {
                "LEFT JOIN (SELECT c.id FROM chats c
                     JOIN chat_members m ON m.chat_id = c.id AND m.user_id = $1
                     WHERE c.kind = 'session') found ON found.id = calls.chat_id"
            }
            UsageGroup::Agent | UsageGroup::Model | UsageGroup::Provider => "",
        };
        let spans: Vec<SpanUse> = sqlx::query_as(&format!(
            "{CALLS} SELECT {key} AS key, {job} AS job, span, count(*)::bigint AS calls,
                 sum(prompt_tokens)::bigint AS prompt, sum(cached_tokens)::bigint AS cached,
                 sum(completion_tokens)::bigint AS completion, sum(cost)::float8 AS cost
             FROM calls {chats}
             WHERE ($5::text IS NULL OR agent = $5) AND ($6::text IS NULL OR model = $6)
             GROUP BY 1, 2, 3 ORDER BY 1, 2, 3"
        ))
        .bind(user)
        .bind(&asked.starts)
        .bind(&embedding_models)
        .bind(asked.until)
        .bind(asked.agent.map(Into::<&'static str>::into))
        .bind(&asked.model)
        .fetch_all(&self.pool)
        .await?;

        let used: Vec<(Option<String>, String)> = sqlx::query_as(&format!(
            "{CALLS} SELECT DISTINCT agent, model FROM calls ORDER BY 1, 2"
        ))
        .bind(user)
        .bind(&asked.starts)
        .bind(&embedding_models)
        .bind(asked.until)
        .fetch_all(&self.pool)
        .await?;
        let mut agents: Vec<AgentName> = used
            .iter()
            .filter_map(|(agent, _)| agent.as_deref()?.parse().ok())
            .collect();
        agents.dedup();
        let mut models: Vec<String> = used.into_iter().map(|(_, model)| model).collect();
        models.sort();
        models.dedup();

        let mut rows: Vec<UsageRow> = Vec::new();

        for same in spans.chunk_by(|a, b| a.key == b.key && a.job == b.job) {
            rows.push(usage_row(asked, same)?);
        }

        rows.sort_by_key(|row| std::cmp::Reverse(all_tokens(row)));
        fold_smallest(&mut rows);

        if asked.by == UsageGroup::Chat {
            self.name_chats(&mut rows).await?;
        }

        Ok(UsageBreakdown {
            rows,
            agents,
            models,
            until: asked.until,
        })
    }

    /// Writes the titles of the chats `rows` are about.
    async fn name_chats(&self, rows: &mut [UsageRow]) -> Result<()> {
        let ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|row| match row.subject {
                UsageSubject::Chat { id, .. } => id,
                _ => None,
            })
            .collect();
        let mut titles: HashMap<Uuid, Option<String>> = sqlx::query_as(&format!(
            "SELECT c.id, {SESSION_TITLE} FROM chats c WHERE c.id = ANY($1)"
        ))
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();

        for row in rows {
            if let UsageSubject::Chat {
                id: Some(id),
                title,
            } = &mut row.subject
            {
                *title = titles.remove(id).flatten();
            }
        }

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
        let run = charge.work.run_id();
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

    /// What turn `run` of `chat` used so far, with the agents it started.
    pub(crate) async fn turn_usage(&self, chat: Uuid, run: &str) -> Result<Option<UsageTotals>> {
        let sums: Sums = sqlx::query_as(&format!(
            "SELECT {SUMS} FROM chat_usage WHERE chat_id = $1 AND run_id = $2"
        ))
        .bind(chat)
        .bind(run)
        .fetch_one(&self.pool)
        .await?;
        Ok(totals(sums))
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

        // Who served that turn, by the calls kept since providers were recorded.
        let served_by: Vec<String> = sqlx::query_scalar(
            "SELECT provider FROM model_calls WHERE chat_id = $1 AND provider IS NOT NULL
                 AND run_id = (
                     SELECT run_id FROM chat_usage WHERE chat_id = $1 AND run_id <> ''
                     ORDER BY created_at DESC, run_id DESC LIMIT 1)
             GROUP BY provider ORDER BY min(id)",
        )
        .bind(chat)
        .fetch_all(&self.pool)
        .await?;

        let background_served_by: Vec<String> = sqlx::query_scalar(
            "SELECT provider FROM model_calls WHERE chat_id = $1 AND provider IS NOT NULL
                 AND run_id = ''
             GROUP BY provider ORDER BY min(id)",
        )
        .bind(chat)
        .fetch_all(&self.pool)
        .await?;

        Ok(ChatUsage {
            turns: totals(turns),
            background: totals(background),
            last_turn: totals(last_turn),
            served_by,
            background_served_by,
        })
    }

    /// The providers that served `user`'s calls over the last 24 hours, by
    /// OpenRouter model id: the most called model first, each model's
    /// busiest provider first, and who served its latest call.
    pub(crate) async fn served_last_day(&self, user: &str) -> Result<Vec<ModelServed>> {
        let rows: Vec<(String, String, i64, bool)> = sqlx::query_as(
            "WITH recent AS (
                 SELECT regexp_replace(model, '^openrouter:', '') AS id, provider, id AS call
                 FROM model_calls
                 WHERE user_id = $1 AND provider IS NOT NULL
                     AND created_at > now() - interval '24 hours'
             )
             SELECT id, provider, count(*)::bigint,
                 bool_or(call = (SELECT max(call) FROM recent latest WHERE latest.id = recent.id))
             FROM recent GROUP BY id, provider ORDER BY id, count(*) DESC, provider",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        let mut served: Vec<ModelServed> = Vec::new();

        for (model, provider, calls, latest) in rows {
            let calls = u32::try_from(calls).unwrap_or(u32::MAX);
            let last = latest.then(|| provider.clone());
            let host = HostCalls { provider, calls };

            match served.last_mut() {
                Some(entry) if entry.model == model => {
                    entry.hosts.push(host);
                    entry.calls = entry.calls.saturating_add(calls);
                    entry.last = entry.last.take().or(last);
                }
                _ => served.push(ModelServed {
                    model,
                    hosts: vec![host],
                    calls,
                    last,
                }),
            }
        }

        served.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.model.cmp(&b.model)));
        Ok(served)
    }

    /// Calls and total tokens sent through ChatGPT plan models (`openai:*`)
    /// for `user` today (UTC) and over the last 7 UTC days.
    pub(crate) async fn chatgpt_usage_summary(&self, user: &str) -> Result<ChatGptUsageSummary> {
        let (calls_today, tokens_today, calls_week, tokens_week): (i64, i64, i64, i64) =
            sqlx::query_as(
                "SELECT
                     COALESCE(sum(calls) FILTER (WHERE day = (now() AT TIME ZONE 'UTC')::date), 0)::bigint,
                     COALESCE(sum(prompt_tokens + completion_tokens) FILTER (WHERE day = (now() AT TIME ZONE 'UTC')::date), 0)::bigint,
                     COALESCE(sum(calls), 0)::bigint,
                     COALESCE(sum(prompt_tokens + completion_tokens), 0)::bigint
                 FROM token_usage
                 WHERE user_id = $1
                   AND model LIKE 'openai:%'
                   AND day >= (now() AT TIME ZONE 'UTC')::date - 6",
            )
            .bind(user)
            .fetch_one(&self.pool)
            .await?;

        Ok(ChatGptUsageSummary {
            tokens_today: u64::try_from(tokens_today).unwrap_or_default(),
            tokens_week: u64::try_from(tokens_week).unwrap_or_default(),
            calls_today: u32::try_from(calls_today).unwrap_or(u32::MAX),
            calls_week: u32::try_from(calls_week).unwrap_or(u32::MAX),
        })
    }
}

/// The row of `spans`, which are all of one key.
fn usage_row(asked: &GetUsageBreakdown, spans: &[SpanUse]) -> Result<UsageRow> {
    let first = spans.first().context("a row has a time span")?;
    let key = first.key.clone();
    let subject = match asked.by {
        UsageGroup::Agent => UsageSubject::Agent {
            agent: key.map(|name| name.parse().unwrap_or(AgentName::Unknown)),
            job: first.job.clone().map(job_named),
        },
        UsageGroup::Model => UsageSubject::Model {
            model: key.unwrap_or_default(),
        },
        UsageGroup::Provider => UsageSubject::Provider { provider: key },
        UsageGroup::Chat => UsageSubject::Chat {
            id: key.map(|id| id.parse()).transpose()?,
            title: None,
        },
    };
    let mut row = UsageRow {
        subject,
        totals: UsageTotals::default(),
        tokens: vec![0; asked.starts.len()],
    };

    for span in spans {
        let used = totals(span.sums).context("a counted time span has calls")?;
        let index = usize::try_from(span.span - 1)?;
        row.tokens[index] = used.input_tokens + used.output_tokens;
        add_totals(&mut row.totals, &used);
    }

    Ok(row)
}

fn all_tokens(row: &UsageRow) -> u64 {
    row.totals.input_tokens + row.totals.output_tokens
}

fn add_totals(sum: &mut UsageTotals, more: &UsageTotals) {
    sum.calls = sum.calls.saturating_add(more.calls);
    sum.input_tokens += more.input_tokens;
    sum.output_tokens += more.output_tokens;
    sum.cached_tokens += more.cached_tokens;
    sum.cost += more.cost;
}

/// Sums the rows past the largest `MAX_BREAKDOWN_ROWS` into one.
fn fold_smallest(rows: &mut Vec<UsageRow>) {
    if rows.len() <= MAX_BREAKDOWN_ROWS {
        return;
    }

    let smallest = rows.split_off(MAX_BREAKDOWN_ROWS);
    let mut rest = UsageRow {
        subject: UsageSubject::Rest {
            count: u32::try_from(smallest.len()).unwrap_or(u32::MAX),
        },
        totals: UsageTotals::default(),
        tokens: vec![0; smallest[0].tokens.len()],
    };

    for row in &smallest {
        add_totals(&mut rest.totals, &row.totals);

        for (sum, tokens) in rest.tokens.iter_mut().zip(&row.tokens) {
            *sum += tokens;
        }
    }

    rows.push(rest);
}

/// The job stored as `name`.
fn job_named(name: String) -> ModelUse {
    ModelUse::deserialize(StringDeserializer::<serde::de::value::Error>::new(name))
        .unwrap_or(ModelUse::Unknown)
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
