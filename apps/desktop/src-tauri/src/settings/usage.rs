//! What the assistant's agents used, and what the background ones changed.

use crate::{
    error::{Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{AgentLogPage, AgentMetrics, GetAgentMetrics, ListAgentLog};

/// The model use per agent; `None` from a server too old to say.
#[tauri::command]
pub async fn agent_metrics(thingy: Service<'_>) -> Result<Option<AgentMetrics>> {
    match thingy.call(GetAgentMetrics {}).await {
        Ok(metrics) => Ok(Some(metrics)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// What background agents changed, older than the entry `before`; `None`
/// from a server too old to say.
#[tauri::command]
pub async fn agent_log(thingy: Service<'_>, before: Option<i64>) -> Result<Option<AgentLogPage>> {
    match thingy.call(ListAgentLog { before }).await {
        Ok(page) => Ok(Some(page)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}
