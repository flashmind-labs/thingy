//! A shell command on the user's Mac, through its desktop link:
//! `mac_run_command` runs it with their login shell and returns its exit
//! code and the end of its output. The model uses it instead of typing into
//! Terminal, where keystrokes can land in another window.
//!
//! It runs without asking: the user chose that. [`ASKS_BEFORE_RUNNING`] is
//! the one switch that turns a card before every command back on. Like
//! Homebrew it is outside the user's rules, so neither Always nor a turn's
//! Mac allow covers it.

use super::{connect::keep_alive, sessions::Place};
use crate::{
    app::desktop::{MacError, ask_once},
    apps::permissions::{
        ApprovalPayload,
        safety::{self, Risk},
    },
    protocol::{
        Approval, ApprovalField, SessionHost,
        desktop::{COMMAND_TIMEOUT_MAX_SECS, CommandRun, Reply, Request},
    },
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};

pub(crate) const NAME: &str = "mac_run_command";

/// Whether every command shows the user a card and runs only once they allow
/// it. Off by the user's choice: commands run without asking.
pub(crate) const ASKS_BEFORE_RUNNING: bool = false;

/// How long a command may run when the call does not say.
const DEFAULT_TIMEOUT_SECS: u64 = COMMAND_TIMEOUT_MAX_SECS;
/// How long past the command's own timeout the Mac may take to answer.
const REPLY_MARGIN: Duration = Duration::from_secs(30);

/// The card's app and action, when [`ASKS_BEFORE_RUNNING`].
pub(crate) const APP_NAME: &str = "Mac";
pub(crate) const ACTION: &str = "run a command";

/// One call's arguments, for this tool and `server_run_command`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) command: String,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) timeout_secs: u64,
}

impl TryFrom<&Value> for Call {
    type Error = String;

    fn try_from(args: &Value) -> Result<Self, Self::Error> {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|command| !command.is_empty())
            .ok_or("Give the command.")?
            .to_owned();
        let cwd = args
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|cwd| !cwd.is_empty())
            .map(PathBuf::from);
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, COMMAND_TIMEOUT_MAX_SECS);

        Ok(Self {
            command,
            cwd,
            timeout_secs,
        })
    }
}

impl Call {
    fn card(&self) -> Approval {
        let field = |label: &str, value: String| ApprovalField {
            label: label.to_owned(),
            value,
            item: None,
            email: None,
        };
        let mut fields = vec![field("Runs", self.command.clone())];

        if let Some(cwd) = &self.cwd {
            fields.push(field("In", cwd.display().to_string()));
        }

        Approval {
            app: APP_NAME.to_owned(),
            action: ACTION.to_owned(),
            fields,
        }
    }
}

/// Whether a call asks for a command session rather than one run.
pub(crate) fn interactive(args: &Value) -> bool {
    args.get("interactive").and_then(Value::as_bool) == Some(true)
}

/// What the model reads of a finished command.
pub(crate) fn report(run: &CommandRun) -> String {
    let ended = match (run.timed_out, run.exit_code) {
        (true, _) => "It ran out of time and was stopped.".to_owned(),
        (false, Some(code)) => format!("Exit code {code}."),
        (false, None) => "A signal ended it.".to_owned(),
    };
    let stream = |name: &str, text: &str| match text.trim().is_empty() {
        true => format!("{name}: (nothing)"),
        false => format!("{name}:\n{text}"),
    };

    format!(
        "{ended}\n{}\n{}",
        stream("stdout", &run.stdout),
        stream("stderr", &run.stderr)
    )
}

pub(crate) struct RunCommandTool {
    pub(crate) desktop: Connection,
    /// The call the user just allowed, when [`ASKS_BEFORE_RUNNING`].
    pub(crate) approved: Option<String>,
    /// Where `interactive` starts a session.
    pub(crate) sessions: Option<Place>,
}

#[async_trait]
impl Tool for RunCommandTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "Run a shell command on the user's Mac with their interactive login zsh (their .zprofile and \
         .zshrc, so Homebrew is on PATH) and read its exit code and the end of its stdout and stderr. Use this whenever \
         a task needs the command line: never open Terminal and type commands into it. \
         Without interactive it takes no input (pass flags such as -y). With interactive: true \
         it starts in a terminal of its own with its input open and returns a session such as \
         mac-1 and its first output: use command_session to read it and type lines, and \
         ask_secret when it asks for a password or code. It runs in the home folder unless cwd is given, for at most \
         timeout_secs (default 900, also the most), then everything it started is stopped. \
         Send the output of anything left running in the background to a file. Never use it \
         to type into or control other apps."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The command line, as typed in zsh."
                },
                "cwd": {
                    "type": "string",
                    "description": "The folder to run in, such as ~/Projects/site. Default the home folder."
                },
                "timeout_secs": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": COMMAND_TIMEOUT_MAX_SECS,
                    "description": "Seconds before it is stopped. Default 900, the most."
                },
                "interactive": {
                    "type": "boolean",
                    "description": "Keep it running with its input open, as a session, for logins and prompts. timeout_secs does not apply."
                }
            },
            "required": ["command"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(COMMAND_TIMEOUT_MAX_SECS + 2 * REPLY_MARGIN.as_secs())
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("command").and_then(Value::as_str) {
            Some(command) => format!("Running {} on the Mac", command.trim()),
            None => "Running a command on the Mac".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let call = match Call::try_from(&ctx.args) {
            Ok(call) => call,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        // Commands run without asking, but never ones that read the user's
        // secrets or change Thingy's settings.
        if let Some(Risk::Blocked(why)) = safety::command(&call.command) {
            log::info!("refused a command on the Mac: {why}");
            return Ok(ToolResult::failure(
                id,
                format!(
                    "Not run: {why}. Thingy never does this. Tell the user, and do not try \
                     another way."
                ),
            ));
        }

        if ASKS_BEFORE_RUNNING && self.approved.as_deref() != Some(id) {
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload {
                    approval: call.card(),
                }),
            ));
        }

        if interactive(&ctx.args) {
            let started = match &self.sessions {
                Some(place) => place.start(SessionHost::Mac, &call).await,
                None => Err("Interactive commands are not available here.".to_owned()),
            };

            return Ok(match started {
                Ok(said) => ToolResult::success(id, said),
                Err(reason) => ToolResult::failure(id, reason),
            });
        }

        let wait = Duration::from_secs(call.timeout_secs) + REPLY_MARGIN;
        let request = Request::RunCommand {
            command: call.command,
            cwd: call.cwd,
            timeout_secs: call.timeout_secs,
        };

        Ok(
            match keep_alive(
                &ctx,
                "Running a command on the Mac",
                ask_once(&self.desktop, &request, wait),
            )
            .await
            {
                Ok(Reply::Ran(run)) if run.timed_out => ToolResult::failure(id, report(&run)),
                Ok(Reply::Ran(run)) => ToolResult::success(id, report(&run)),
                Ok(Reply::Failed { reason, .. }) => ToolResult::failure(id, reason),
                Ok(other) => ToolResult::failure(
                    id,
                    format!("The Mac gave an unexpected answer: {other:?}."),
                ),
                Err(MacError::Stopped) => ToolResult::failure(
                    id,
                    "The user stopped Thingy on their Mac, so the command did not run.",
                ),
                Err(MacError::Lost(why)) => ToolResult::failure(
                    id,
                    format!(
                        "The command did not finish on the Mac ({why}). Thingy on the Mac may \
                         need an update to run commands. Tell the user in one line, and do not \
                         type the command into Terminal instead."
                    ),
                ),
            },
        )
    }
}

#[cfg(test)]
#[path = "../tests/tools_shell.rs"]
mod tests;
