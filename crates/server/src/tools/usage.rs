//! `token_usage`: what the agent's model calls used so far.

use crate::{protocol::UsageTotals, store::Store};
use async_trait::async_trait;
use flashmind::types::{
    TokenUsage,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub(crate) const NAME: &str = "token_usage";

/// What one spawned agent used, from the events of its run.
#[derive(Debug, Default)]
pub(crate) struct Spent {
    calls: u32,
    input: u64,
    cached: u64,
    output: u64,
    /// The latest model call. A provider may report it more than once, each time in full.
    latest: Option<TokenUsage>,
}

impl Spent {
    /// Takes a report of the latest model call.
    pub(crate) fn report(&mut self, usage: TokenUsage) {
        self.latest = Some(usage);
    }

    /// Counts the latest model call, which ended.
    pub(crate) fn end_call(&mut self) {
        let Some(usage) = self.latest.take() else {
            return;
        };
        self.calls += 1;
        self.input += u64::from(usage.prompt_tokens);
        self.cached += u64::from(usage.cache_read_tokens);
        self.output += u64::from(usage.completion_tokens);
    }

    fn shown(&self) -> Value {
        json!({
            "model_calls": self.calls,
            "input_tokens": self.input,
            "cached_input_tokens": self.cached,
            "output_tokens": self.output,
        })
    }
}

/// Tells an agent what its turn and chat used.
pub(crate) struct UsageTool {
    pub(crate) store: Store,
    pub(crate) chat: Uuid,
    pub(crate) run: String,
    /// What the spawned agent that has the tool used; `None` for the turn's own model.
    pub(crate) agent: Option<Arc<Mutex<Spent>>>,
}

fn shown(totals: Option<&UsageTotals>) -> Value {
    totals.map_or(Value::Null, |totals| {
        json!({
            "model_calls": totals.calls,
            "input_tokens": totals.input_tokens,
            "cached_input_tokens": totals.cached_tokens,
            "output_tokens": totals.output_tokens,
            "cost_usd": totals.cost,
        })
    })
}

#[async_trait]
impl Tool for UsageTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Get the tokens and cost used so far, as JSON: `turn` is this turn with the agents it \
         started, `chat` is every turn of this chat so far, and `agent` is you alone when you are a \
         started agent. `input_tokens` includes `cached_input_tokens`, which cost less. The \
         latest model call may not be counted yet."
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object", "properties": {}, "additionalProperties": false })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, _: &Value) -> String {
        "Checking token usage".to_owned()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let turn = self.store.turn_usage(self.chat, &self.run).await?;
        let chat = self.store.chat_usage(self.chat).await?.turns;
        let mut usage = json!({
            "turn": shown(turn.as_ref()),
            "chat": shown(chat.as_ref()),
        });

        if let Some(agent) = &self.agent {
            usage["agent"] = crate::lock(agent).shown();
        }

        Ok(ToolResult::success(ctx.tool_call_id, usage.to_string()))
    }
}
