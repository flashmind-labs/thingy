//! Keeps a turn's app calls to a few at a time, however many the model makes in one reply.

use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Most app calls of one turn that run at the same time.
pub(crate) const AT_ONCE: usize = 8;

/// Wraps `tools` so at most [`AT_ONCE`] of their calls run at once; the rest wait their turn.
pub(crate) fn wrap(tools: Vec<Arc<dyn Tool>>) -> Vec<Arc<dyn Tool>> {
    let permits = Arc::new(Semaphore::new(AT_ONCE));
    tools
        .into_iter()
        .map(|tool| {
            Arc::new(Bounded {
                tool,
                permits: permits.clone(),
            }) as Arc<dyn Tool>
        })
        .collect()
}

struct Bounded {
    tool: Arc<dyn Tool>,
    permits: Arc<Semaphore>,
}

#[async_trait]
impl Tool for Bounded {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        // The semaphore is never closed, so this waits rather than fails.
        let _permit = self.permits.acquire().await?;
        self.tool.execute(ctx).await
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.tool.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }
}

#[cfg(test)]
#[path = "../tests/apps_bound.rs"]
mod tests;
