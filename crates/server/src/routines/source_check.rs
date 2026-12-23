//! The read a scheduled routine makes before its agent starts: when the source says the same as
//! at the last run, there is nothing to tell and no run.

use crate::{account::user::User, apps::permissions};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, TimeDelta, Utc};
use flashmind::{core::CancellationToken, types::tool::ToolContext};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// A routine runs anyway this long after its last run, so one whose note names an end reaches it.
const RUN_ANYWAY: TimeDelta = TimeDelta::days(7);

/// One call of a read tool of the user's connected apps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SourceCheck {
    pub(crate) tool: String,
    pub(crate) arguments: Value,
}

/// A routine's check and what it read when a run last started.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheckState {
    pub(crate) check: SourceCheck,
    pub(crate) seen: Option<String>,
    pub(crate) run_at: Option<DateTime<Utc>>,
}

/// What a routine's source says now, next to what it said at the last run.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    /// The hash of what was read; `None` without a check or when the read failed.
    now: Option<String>,
    seen: Option<String>,
    run_at: Option<DateTime<Utc>>,
}

impl Reading {
    /// Whether the source says what it said when a run last started, and that was not long ago.
    pub(crate) fn unchanged(&self) -> bool {
        self.now.is_some()
            && self.now == self.seen
            && self.run_at.is_some_and(|at| Utc::now() - at < RUN_ANYWAY)
    }

    /// Keeps what was read as what the run of `routine` that just started knows.
    pub(crate) async fn started(&self, user: &User, routine: Uuid) {
        let Some(now) = &self.now else {
            return;
        };

        if let Err(error) = user.source_seen(routine, now).await {
            log::warn!("unable to save a routine's source: {error:#}; job_id={routine}");
        }
    }
}

/// Reads the source of `routine`. A failed read counts as changed, so the agent looks itself.
pub(crate) async fn read(user: &User, routine: Uuid) -> Reading {
    let state = match user.source_check(routine).await {
        Ok(Some(state)) => state,
        Ok(None) => return Reading::default(),
        Err(error) => {
            log::warn!("unable to load a routine's source check: {error:#}; job_id={routine}");
            return Reading::default();
        }
    };
    let now = match call(user, &state.check).await {
        Ok(output) => Some(blake3::hash(output.as_bytes()).to_hex().to_string()),
        Err(error) => {
            log::warn!("unable to read a routine's source: {error:#}; job_id={routine}");
            None
        }
    };

    Reading {
        now,
        seen: state.seen,
        run_at: state.run_at,
    }
}

/// Runs `check` and returns what it read; an error for a tool that is missing or can act.
pub(crate) async fn call(user: &User, check: &SourceCheck) -> Result<String> {
    let (composio, mcp) = tokio::join!(user.app_tools(), user.mcp_tools());
    let mut said = mcp.said;
    said.extend(composio.said);
    let tool = composio
        .tools
        .into_iter()
        .chain(mcp.tools)
        .find(|tool| tool.name() == check.tool)
        .with_context(|| format!("no connected app has the tool {}", check.tool))?;

    ensure!(
        permissions::app_call_acts(&check.tool, &check.arguments, &composio.hinted, &said)
            == Some(false),
        "{} can change something, so it cannot be a check",
        check.tool
    );

    let cancel = CancellationToken::new();
    let context = ToolContext::new("source-check", check.arguments.clone(), None, &cancel);
    let result = timeout(READ_TIMEOUT, tool.execute(context))
        .await
        .context("the read timed out")??;

    if !result.is_success() {
        bail!("{} failed", check.tool);
    }

    Ok(result.output())
}

#[cfg(test)]
#[path = "../tests/routines_source_check.rs"]
mod tests;
