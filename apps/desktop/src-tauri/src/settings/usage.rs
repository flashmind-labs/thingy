//! What the assistant's agents used, and what the background ones changed.

use crate::{
    error::{Result, known},
    thingy::Service,
};
use thingy_proto::{
    AgentLogPage, AgentMetrics, AgentName, GetAgentMetrics, GetUsageBreakdown, ListAgentLog,
    UsageBreakdown, UsageGroup,
};

/// The model use per agent; `None` from a server too old to say.
#[tauri::command]
pub async fn agent_metrics(thingy: Service<'_>) -> Result<Option<AgentMetrics>> {
    known(thingy.call(GetAgentMetrics {}).await)
}

/// The model use from the first of `starts` to `until`, or now, by `by`; `None` from a server too old to say.
#[tauri::command]
pub async fn usage_breakdown(
    thingy: Service<'_>,
    starts: Vec<i64>,
    by: UsageGroup,
    agent: Option<AgentName>,
    model: Option<String>,
    until: Option<i64>,
) -> Result<Option<UsageBreakdown>> {
    let asked = GetUsageBreakdown {
        starts,
        by,
        agent,
        model,
        until,
    };
    known(thingy.call(asked).await)
}

/// What background agents changed, older than the entry `before`; `None`
/// from a server too old to say.
#[tauri::command]
pub async fn agent_log(thingy: Service<'_>, before: Option<i64>) -> Result<Option<AgentLogPage>> {
    known(thingy.call(ListAgentLog { before }).await)
}
