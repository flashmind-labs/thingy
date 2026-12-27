//! Cloudflare's tools for the assistant, with the sign-in that publishes the server.

use crate::{
    account::user::User,
    apps::{
        custom_mcp::{
            MAX_OUTPUT_BYTES, Offered, description_of, fitted, hint_of, server_tools, tool_name,
        },
        kept,
        mcp::lost_login,
        permissions::{ServerHints, ToolSlug},
        shelf::Group,
    },
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde_json::{Value, json};
use std::sync::{Arc, Weak};

/// What bots and the permission rules know it by. It is longer than the name of
/// any server the user adds, so one they call "Cloudflare" never shares its rules.
pub(crate) const ASSISTANT: &str = "mcp_cloudflare-account";
const LABEL: &str = "Cloudflare";

pub(crate) fn group(offered: &Offered) -> Group {
    Group::custom(ASSISTANT, LABEL).said(offered.instructions.as_deref())
}

/// One tool for each that Cloudflare `offered`, and what it says of them.
pub(crate) fn assistant_tools(
    owner: &Weak<User>,
    offered: &Offered,
) -> (Vec<Arc<dyn Tool>>, ServerHints) {
    let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
    let mut said = ServerHints::new();

    for usable in server_tools(ASSISTANT, &offered.tools) {
        let Some(def) = offered.tools.iter().find(|def| def.name == usable.name) else {
            continue;
        };
        let name = tool_name(ASSISTANT, &def.name);

        if let Some(hint) = hint_of(def) {
            said.insert(ToolSlug::new(&name), hint);
        }

        tools.push(Arc::new(CloudflareTool {
            owner: owner.clone(),
            tool: def.name.clone(),
            name,
            description: format!(
                "{} (the user's Cloudflare account: domains, DNS records and tunnels only)",
                description_of(def)
            ),
            schema: fitted(&def.input_schema),
        }));
    }

    (tools, said)
}

struct CloudflareTool {
    owner: Weak<User>,
    /// The tool's name at Cloudflare.
    tool: String,
    /// The name the agent calls it by.
    name: String,
    description: String,
    schema: Value,
}

#[async_trait]
impl Tool for CloudflareTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.schema.clone()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args = match ctx.args {
            Value::Object(_) => ctx.args.clone(),
            _ => json!({}),
        };
        let Some(owner) = self.owner.upgrade() else {
            return Ok(ToolResult::failure(ctx.tool_call_id, "The user is gone."));
        };

        // The user may have turned it off, or signed out, since the run started.
        if !owner.assistant_has_cloudflare().await? {
            return Ok(ToolResult::failure(
                ctx.tool_call_id,
                "The user turned Cloudflare off for the assistant.",
            ));
        }

        match owner.call_cloudflare(&self.tool, args).await {
            Ok(result) => Ok(kept::tool_result(result, ctx.tool_call_id)),
            Err(error) => {
                log::warn!("mcp: cloudflare/{} failed: {error:#}", self.tool);
                let why = match lost_login(&error) {
                    true => {
                        "Cloudflare needs the user to sign in again in the desktop app, under \
                         Settings > Apps > Integrations > Cloudflare."
                    }
                    false => {
                        "Cloudflare did not answer. A change may have gone through: check before \
                         you try again."
                    }
                };
                Ok(ToolResult::failure(ctx.tool_call_id, why))
            }
        }
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(30)
    }

    fn max_output_bytes(&self) -> usize {
        MAX_OUTPUT_BYTES
    }

    fn concurrent(&self) -> bool {
        false
    }

    fn humanize(&self, _args: &Value) -> String {
        format!("{LABEL}: {}", self.tool.replace('_', " "))
    }
}
