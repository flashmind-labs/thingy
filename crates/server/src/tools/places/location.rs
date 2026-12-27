use crate::account::user::User;
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) struct GetLocationTool {
    pub user: Arc<User>,
}

#[async_trait]
impl Tool for GetLocationTool {
    fn name(&self) -> &str {
        "get_location"
    }
    fn description(&self) -> &str {
        "Get the user's last known location: coordinates, accuracy and when it was taken. Requires the user to have enabled location sharing on their device."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{},"additionalProperties":false})
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let output = match self.user.get_location().await? {
            Some(loc) => format!(
                "Location: {}, {} (accuracy: {}m, timezone: {}, updated: {})",
                loc.latitude,
                loc.longitude,
                loc.accuracy,
                loc.timezone,
                loc.updated_at.to_rfc3339(),
            ),
            None => "Unknown: the user's phone does not share its location. In the phone \
                     app, an Allow location button is under your reply: ask them to tap it, and \
                     do not send them to the settings."
                .to_owned(),
        };
        Ok(ToolResult::success(ctx.tool_call_id, output))
    }
}
