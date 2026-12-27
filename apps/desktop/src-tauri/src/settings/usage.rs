//! What the assistant's agents used, and what the background ones changed.

use crate::{
    error::{Result, known},
    thingy::Service,
};
use thingy_proto::{AgentLogPage, AgentMetrics, GetAgentMetrics, ListAgentLog};

/// The model use per agent; `None` from a server too old to say.
#[tauri::command]
pub async fn agent_metrics(thingy: Service<'_>) -> Result<Option<AgentMetrics>> {
    known(thingy.call(GetAgentMetrics {}).await)
}

/// What background agents changed, older than the entry `before`; `None`
/// from a server too old to say.
#[tauri::command]
pub async fn agent_log(thingy: Service<'_>, before: Option<i64>) -> Result<Option<AgentLogPage>> {
    known(thingy.call(ListAgentLog { before }).await)
}
