//! Homebrew on the user's Mac, through its desktop link: `mac_brew_search`
//! looks for formulae and casks and runs freely; `mac_brew_install` installs
//! one and asks the user every time. Installing software is not like a
//! click, so it is not one of the Mac's tools under the user's rules, and
//! neither Always nor a turn's Mac allow covers it.

use super::connect::keep_alive;
use crate::{
    app::desktop::{MacError, ask_once},
    apps::permissions::ApprovalPayload,
    protocol::{
        Approval, ApprovalField,
        desktop::{BrewName, Reply, Request},
    },
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub(crate) const SEARCH: &str = "mac_brew_search";
pub(crate) const INSTALL: &str = "mac_brew_install";

/// How long a search may take, brew updating itself first included.
const SEARCH_WAIT: Duration = Duration::from_secs(3 * 60);
/// How long an install may take; a large cask downloads for a while.
const INSTALL_WAIT: Duration = Duration::from_secs(20 * 60);

/// The card's app and action. The desktop offers only Allow and Deny for an
/// action starting "install ".
pub(crate) const APP_NAME: &str = "Homebrew";
pub(crate) const ACTION: &str = "install with Homebrew";

/// What a call's name argument says, or why it is not a Homebrew name.
fn name_arg(args: &Value, key: &str) -> Result<BrewName, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Give the {key}."))?
        .parse()
}

/// A failure that says Thingy on the Mac may be too old to know Homebrew.
fn lost(id: &str, what: &str, error: MacError) -> ToolResult {
    match error {
        MacError::Stopped => ToolResult::failure(
            id,
            format!("The user stopped Thingy on their Mac, so the {what} did not run."),
        ),
        MacError::Lost(why) => ToolResult::failure(
            id,
            format!(
                "The {what} did not finish on the Mac ({why}). Thingy on the Mac may need an \
                 update to use Homebrew. Tell the user in one line."
            ),
        ),
    }
}

pub(crate) struct BrewSearchTool {
    pub(crate) desktop: Connection,
}

#[async_trait]
impl Tool for BrewSearchTool {
    fn name(&self) -> &str {
        SEARCH
    }

    fn description(&self) -> &str {
        "Search Homebrew on the user's Mac for command-line tools (formulae) and Mac apps \
         (casks) by one word, such as ripgrep or firefox. Use it to find the exact name before \
         mac_brew_install."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "One word: lowercase letters, digits and @._+-."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(SEARCH_WAIT.as_secs() + 30)
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("query").and_then(Value::as_str) {
            Some(query) => format!("Searching Homebrew for {}", query.trim()),
            None => "Searching Homebrew".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let query = match name_arg(&ctx.args, "query") {
            Ok(query) => query,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let request = Request::BrewSearch { query };

        Ok(
            match keep_alive(
                &ctx,
                "Searching Homebrew",
                ask_once(&self.desktop, &request, SEARCH_WAIT),
            )
            .await
            {
                Ok(Reply::Done { detail }) if detail.trim().is_empty() => {
                    ToolResult::success(id, "Homebrew found nothing by that name.")
                }
                Ok(Reply::Done { detail }) => ToolResult::success(id, detail),
                Ok(Reply::Failed { reason, .. }) => ToolResult::failure(id, reason),
                Ok(other) => ToolResult::failure(
                    id,
                    format!("The Mac gave an unexpected answer: {other:?}."),
                ),
                Err(error) => lost(id, "search", error),
            },
        )
    }
}

pub(crate) struct BrewInstallTool {
    pub(crate) desktop: Connection,
    /// The call the user just allowed, which installs.
    pub(crate) approved: Option<String>,
}

impl BrewInstallTool {
    fn card(name: &BrewName, cask: bool) -> Approval {
        let field = |label: &str, value: String| ApprovalField {
            label: label.to_owned(),
            value,
            item: None,
            email: None,
        };
        let (kind, command) = match cask {
            true => ("A Mac app (cask)", format!("brew install --cask {name}")),
            false => (
                "A command-line tool (formula)",
                format!("brew install --formula {name}"),
            ),
        };
        Approval {
            app: APP_NAME.to_owned(),
            action: ACTION.to_owned(),
            fields: vec![
                field("Install", name.to_string()),
                field("What", kind.to_owned()),
                field("Runs", command),
            ],
        }
    }
}

#[async_trait]
impl Tool for BrewInstallTool {
    fn name(&self) -> &str {
        INSTALL
    }

    fn description(&self) -> &str {
        "Install a command-line tool (formula) or a Mac app (cask, set cask) with Homebrew on \
         the user's Mac, by its exact Homebrew name from mac_brew_search. Only when the user \
         asked for it. Every install shows the user a card and runs only once they allow it; \
         it can take minutes, and returns the end of brew's output."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The formula or cask name, such as ripgrep or firefox."
                },
                "cask": {
                    "type": "boolean",
                    "description": "A Mac app (cask) rather than a command-line tool. Default false."
                }
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    // One install at a time: brew holds a lock while it works.
    fn concurrent(&self) -> bool {
        false
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(INSTALL_WAIT.as_secs() + 30)
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("name").and_then(Value::as_str) {
            Some(name) => format!("Installing {} with Homebrew", name.trim()),
            None => "Installing with Homebrew".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let name = match name_arg(&ctx.args, "name") {
            Ok(name) => name,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let cask = ctx.args.get("cask").and_then(Value::as_bool) == Some(true);

        if self.approved.as_deref() != Some(id) {
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload {
                    approval: Self::card(&name, cask),
                }),
            ));
        }

        let request = Request::BrewInstall {
            name: name.clone(),
            cask,
        };
        let progress = format!("Installing {name}");

        Ok(
            match keep_alive(
                &ctx,
                &progress,
                ask_once(&self.desktop, &request, INSTALL_WAIT),
            )
            .await
            {
                Ok(Reply::Done { detail }) => ToolResult::success(
                    id,
                    format!("The user allowed it: installed {name} with Homebrew.\n{detail}"),
                ),
                Ok(Reply::Failed { reason, .. }) => {
                    ToolResult::failure(id, format!("{name} was not installed: {reason}"))
                }
                Ok(other) => ToolResult::failure(
                    id,
                    format!("The Mac gave an unexpected answer: {other:?}."),
                ),
                Err(error) => lost(id, "install", error),
            },
        )
    }
}

#[cfg(test)]
#[path = "../tests/tools_brew.rs"]
mod tests;
