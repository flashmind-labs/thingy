//! Slack feed placeholder (Slack now connects as a custom MCP server).

use crate::{account::user::User, agent::decision::DecisionTool, app::App};
use anyhow::{Result, bail};
use std::fmt;

/// The Slack feed slug, kept for stored feed rows.
pub const SLACK: &str = "slack";

/// How a Slack feed run went.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    listed: usize,
    windows: usize,
    passed: usize,
    learned: usize,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Outcome {
            listed,
            windows,
            passed,
            learned,
        } = self;
        write!(
            f,
            "listed={listed} windows={windows} passed={passed} learned={learned}"
        )
    }
}

pub(crate) async fn sync(_app: &App, _decision: &DecisionTool, _user: &User) -> Result<Outcome> {
    Ok(Outcome::default())
}

pub(crate) async fn evidence(_user: &User, _term: &str) -> Result<Vec<String>> {
    bail!("Slack is connected via custom MCP servers now")
}
