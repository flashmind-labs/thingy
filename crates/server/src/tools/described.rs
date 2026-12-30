//! A tool from flashmind with Thingy's own description, for one whose text
//! says something untrue here, such as asking the user for a time zone the
//! context already gives.

use async_trait::async_trait;
use flashmind::types::{
    ToolNamespace,
    tool::{Tool, ToolContext, ToolResult},
};
use serde_json::Value;
use std::sync::Arc;

/// `inner`, described to the model as `description`.
pub(crate) fn described(inner: Arc<dyn Tool>, description: &'static str) -> Arc<dyn Tool> {
    Arc::new(Described { inner, description })
}

struct Described {
    inner: Arc<dyn Tool>,
    description: &'static str,
}

#[async_trait]
impl Tool for Described {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.description
    }

    fn parameters(&self) -> Value {
        self.inner.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        self.inner.execute(ctx).await
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.inner.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.inner.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.inner.max_output_lines()
    }

    fn concurrent(&self) -> bool {
        self.inner.concurrent()
    }

    fn deferred(&self) -> bool {
        self.inner.deferred()
    }

    fn namespace(&self) -> Option<&ToolNamespace> {
        self.inner.namespace()
    }

    fn supports_background(&self) -> bool {
        self.inner.supports_background()
    }

    fn humanize(&self, args: &Value) -> String {
        self.inner.humanize(args)
    }
}

/// `get_time`, which tells the time in UTC; the context's Time line already
/// gives the user's local time.
pub(crate) fn time_tool() -> Arc<dyn Tool> {
    described(
        Arc::new(flashmind::tools::time::TimeTool),
        "Get the current date and time in UTC. The Time line in the context gives the \
         user's local time and time zone; use this only when you need the exact time now.",
    )
}
