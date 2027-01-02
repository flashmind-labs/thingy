//! Commands that keep running with their input open. `run_command` starts
//! one with `interactive`, on the server or the Mac; `command_session`
//! reads what it printed, types a line into it or stops it; `ask_secret`
//! shows the user a card for a password the command asks for, which goes to
//! its input without the model reading it.
//!
//! A session belongs to the chat that started it and ends when left alone
//! for a while, when it is stopped, or when a turn of the chat is cancelled.
//! Every tool result of a chat hides the secrets typed into its server
//! sessions and the values of the user's saved secrets ([`scrub`]); the Mac
//! hides those typed into its own.

use crate::tools::{
    args::text, connect::keep_alive, shell::Call, shell::command_secrets::Vault,
    shell::server_shell,
};
use crate::{
    app::{
        App,
        desktop::{MacError, ask_once},
        terminals::{ChatKey, SecretOutcome, Started},
    },
    apps::permissions::safety::{self, Risk},
    protocol::{
        CommandSession, SessionHost,
        desktop::{Reply, Request, SessionRead},
    },
};
use async_trait::async_trait;
use flashmind::types::{
    ContentPart, ToolNamespace, ToolRegistry,
    tool::{Tool, ToolContext, ToolResult},
};
use iroh::endpoint::Connection;
use secrecy::SecretString;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use thingy_terminal::{Lifeline, Output, Scrubber};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

pub(crate) const SESSION: &str = "command_session";
pub(crate) const ASK_SECRET: &str = "ask_secret";

/// How long a start or a typed line waits for what follows.
const FIRST_WAIT: Duration = Duration::from_secs(3);
/// The longest a read waits for something new.
const MAX_WAIT_SECS: u64 = 60;
/// How long a secret card waits for the user: well within the turn's own
/// limit, so a slow answer does not end the turn and its sessions with it.
const SECRET_WAIT: Duration = Duration::from_secs(10 * 60);
/// The longest a command on the Mac is followed.
const MAC_COMMAND_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);
/// How long past its own wait the Mac may take to answer.
const REPLY_MARGIN: Duration = Duration::from_secs(30);

/// Where a turn may keep command sessions, and for which chat.
#[derive(Clone)]
pub(crate) struct Place {
    pub(crate) app: Arc<App>,
    pub(crate) owner: ChatKey,
    /// The server runs commands.
    pub(crate) server: bool,
    /// The Mac runs commands for this turn.
    pub(crate) mac: Option<Connection>,
}

impl Place {
    /// Whether any host takes sessions.
    pub(crate) fn any(&self) -> bool {
        self.server || self.mac.is_some()
    }

    /// What runs in `session` of the chat, while it may still run.
    pub(crate) fn running(&self, session: CommandSession) -> Option<String> {
        let started = self.app.terminals().describe(&self.owner, session)?;
        Some(started.command)
    }

    /// Starts `call` as a session on `host`; what the model reads.
    pub(crate) async fn start(&self, host: SessionHost, call: &Call) -> Result<String, String> {
        if let Some(reason) = server_shell::refuses_agent_browser(&call.command) {
            return Err(reason.to_owned());
        }

        let shown_cwd = call
            .cwd
            .as_ref()
            .map(|cwd| cwd.display().to_string())
            .unwrap_or_default();

        match host {
            SessionHost::Server => {
                if !self.server {
                    return Err("This server does not run commands.".to_owned());
                }

                let mut command = server_shell::session_command(&call.command, call.cwd.as_deref());
                let lifeline = Lifeline::attach(&mut command);
                let (number, session) = self
                    .app
                    .terminals()
                    .server
                    .start(self.owner.clone(), command, &call.command, shown_cwd)
                    .map_err(|e| format!("The command could not start: {e}"))?;
                let output = session.read(FIRST_WAIT, &self.others()).await;

                if let Some(mut left) = server_shell::still_running(lifeline).await {
                    self.app
                        .terminals()
                        .running_until(
                            &self.owner,
                            &call.command,
                            async move { left.released().await },
                        );
                }

                Ok(self.report_first(server_read(number, output), host))
            }
            SessionHost::Mac => {
                if let Some(Risk::Blocked(why)) = safety::command(&call.command) {
                    log::info!("refused a command session on the Mac: {why}");
                    return Err(format!(
                        "Not run: {why}. Thingy never does this. Tell the user, and do not try \
                         another way."
                    ));
                }

                let request = Request::StartSession {
                    command: call.command.clone(),
                    cwd: call.cwd.clone(),
                };
                let read = self.ask_mac(&request, FIRST_WAIT).await?;
                self.app.terminals().started_on_mac(
                    &self.owner,
                    read.session,
                    Started {
                        command: call.command.clone(),
                        cwd: shown_cwd,
                    },
                );

                if let (Some(watch), Some(mac)) = (read.watch, &self.mac) {
                    follow_on_mac(self, mac.clone(), &call.command, watch);
                }

                Ok(self.report_first(read, host))
            }
        }
    }

    /// What session `number`, which `host` just started, printed first.
    fn report_first(&self, read: SessionRead, host: SessionHost) -> String {
        let session = CommandSession {
            host,
            number: read.session,
        };
        self.app.terminals().started(&self.owner, session);
        self.report(read, session)
    }

    /// What session `session` printed since the last read.
    async fn read(&self, session: CommandSession, wait: Duration) -> Result<String, String> {
        let read = self.poll(session, wait).await?;
        Ok(self.report(read, session))
    }

    /// The last of what `session` printed, up to now. The assistant still gets what it did not
    /// read. `None` once the session is gone.
    pub(crate) async fn last_output(&self, session: CommandSession) -> Option<String> {
        let read = self.poll(session, Duration::ZERO).await.ok()?;
        let terminals = self.app.terminals();
        Some(terminals.peek(&self.owner, session, &read.output))
    }

    /// Keeps `session` open while a card about it waits, until the next turn of the chat.
    pub(crate) fn keep_open(&self, session: CommandSession) {
        let terminals = self.app.terminals();
        let done = CancellationToken::new();
        terminals.wait_on(&self.owner, session, done.clone().drop_guard());

        let every = terminals.idle / 3;
        let app = Arc::downgrade(&self.app);
        let (owner, server, mac) = (self.owner.clone(), self.server, self.mac.clone());
        tokio::spawn(async move {
            // Each read counts as a use of the session, on the server and on the Mac.
            while done.run_until_cancelled(sleep(every)).await.is_some() {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let place = Self {
                    app,
                    owner: owner.clone(),
                    server,
                    mac: mac.clone(),
                };

                if place.last_output(session).await.is_none() {
                    return;
                }
            }
        });
    }

    async fn poll(&self, session: CommandSession, wait: Duration) -> Result<SessionRead, String> {
        match session.host {
            SessionHost::Server => {
                let running = self.server_session(session)?;
                let output = running.read(wait, &self.others()).await;

                Ok(server_read(session.number, output))
            }
            SessionHost::Mac => {
                self.mac_session(session)?;
                let request = Request::ReadSession {
                    session: session.number,
                    wait_ms: u32::try_from(wait.as_millis()).unwrap_or(u32::MAX),
                };
                self.ask_mac(&request, wait).await
            }
        }
    }

    /// What the model reads of a session: `read`, after what a card read before it.
    fn report(&self, mut read: SessionRead, session: CommandSession) -> String {
        let terminals = self.app.terminals();
        read.output = terminals.read(&self.owner, session, read.output);
        report(&read, session)
    }

    /// Types `text` and Enter into session `session`, then reads what followed.
    async fn write(&self, session: CommandSession, text: &str) -> Result<String, String> {
        match session.host {
            SessionHost::Server => {
                let running = self.server_session(session)?;
                running
                    .write_line(text)
                    .await
                    .map_err(|e| format!("Could not type into {session}: {e}"))?;
                let output = running.read(FIRST_WAIT, &self.others()).await;

                Ok(self.report(server_read(session.number, output), session))
            }
            SessionHost::Mac => {
                self.mac_session(session)?;
                let request = Request::WriteSession {
                    session: session.number,
                    text: text.to_owned(),
                };
                let read = self.ask_mac(&request, FIRST_WAIT).await?;

                Ok(self.report(read, session))
            }
        }
    }

    /// Stops session `session` and everything it started.
    async fn stop(&self, session: CommandSession) -> Result<String, String> {
        self.app.terminals().forget(&self.owner, session);

        match session.host {
            SessionHost::Server => match self
                .app
                .terminals()
                .server
                .stop(&self.owner, session.number)
            {
                true => Ok(format!("Stopped {session}.")),
                false => Err(missing(session)),
            },
            SessionHost::Mac => {
                self.mac_session(session)?;
                let connection = self.mac_connection()?;
                self.app.terminals().forget_mac(&self.owner, session.number);

                match ask_once(
                    connection,
                    &Request::StopSession {
                        session: session.number,
                    },
                    REPLY_MARGIN,
                )
                .await
                {
                    Ok(Reply::Done { .. }) => Ok(format!("Stopped {session}.")),
                    Ok(Reply::Failed { reason, .. }) => Err(reason),
                    Ok(other) => Err(format!("The Mac gave an unexpected answer: {other:?}.")),
                    Err(error) => Err(mac_error(error)),
                }
            }
        }
    }

    fn server_session(
        &self,
        session: CommandSession,
    ) -> Result<Arc<thingy_terminal::Session>, String> {
        if !self.server {
            return Err("This server does not run commands.".to_owned());
        }

        self.app
            .terminals()
            .server
            .get(&self.owner, session.number)
            .ok_or_else(|| missing(session))
    }

    fn mac_session(&self, session: CommandSession) -> Result<(), String> {
        self.mac_connection()?;

        match self.app.terminals().owns_mac(&self.owner, session.number) {
            true => Ok(()),
            false => Err(missing(session)),
        }
    }

    fn mac_connection(&self) -> Result<&Connection, String> {
        self.mac.as_ref().ok_or_else(|| {
            "Commands on the Mac are not available now: it is not linked, or the user does not \
             let Thingy run commands there."
                .to_owned()
        })
    }

    /// Sends `request` to the Mac, which answers within `wait` and a margin.
    async fn ask_mac(&self, request: &Request, wait: Duration) -> Result<SessionRead, String> {
        let connection = self.mac_connection()?;

        match ask_once(connection, request, wait + REPLY_MARGIN).await {
            Ok(Reply::Session(read)) => Ok(read),
            Ok(Reply::Failed { reason, .. }) => Err(reason),
            Ok(other) => Err(format!("The Mac gave an unexpected answer: {other:?}.")),
            Err(error) => Err(mac_error(error)),
        }
    }

    /// The secrets typed into the chat's server sessions.
    fn others(&self) -> Vec<SecretString> {
        self.app.terminals().secrets(&self.owner)
    }
}

/// Counts `command` as running until the Mac says everything behind `watch`
/// ended, or the link to it is gone.
pub(crate) fn follow_on_mac(place: &Place, mac: Connection, command: &str, watch: u32) {
    place
        .app
        .terminals()
        .running_until(&place.owner, command, async move {
            let request = Request::AwaitCommand { watch };

            if let Err(error) = ask_once(&mac, &request, MAC_COMMAND_LIMIT).await {
                log::debug!("following a command on the Mac: {}", mac_error(error));
            }
        });
}

/// Stops the chat's sessions when the turn is cancelled; a turn that ends
/// on its own leaves them running.
pub(crate) fn stop_on_cancel(place: Place, cancel: CancellationToken, done: CancellationToken) {
    tokio::spawn(async move {
        tokio::select! {
            _ = cancel.cancelled() => {}
            _ = done.cancelled() => return,
        }

        place.app.terminals().release(&place.owner);
        place.app.terminals().server.stop_all(&place.owner);

        let numbers = place.app.terminals().take_mac(&place.owner);
        let Some(connection) = place.mac else {
            return;
        };

        for number in numbers {
            let stop = Request::StopSession { session: number };
            if let Err(error) = ask_once(&connection, &stop, REPLY_MARGIN).await {
                log::debug!(
                    "stopping a Mac session after a cancelled turn: {}",
                    mac_error(error)
                );
            }
        }
    });
}

/// What a read of server session `number` got, as the Mac says it.
fn server_read(number: u32, output: Output) -> SessionRead {
    SessionRead {
        session: number,
        output: output.text,
        running: output.ended.is_none(),
        exit_code: output.ended.and_then(|ended| ended.exit_code()),
        watch: None,
    }
}

/// What the model reads of `session`.
fn report(read: &SessionRead, session: CommandSession) -> String {
    let state = match (read.running, read.exit_code) {
        (true, _) => format!(
            "Session {session} is running. Read it again or type into it with {SESSION}; when \
             it asks for a password, code or key, use {ASK_SECRET}."
        ),
        (false, Some(code)) => format!("Session {session} ended with exit code {code}."),
        (false, None) => format!("Session {session} ended: a signal stopped it."),
    };
    let output = match read.output.trim().is_empty() {
        true => "(nothing new)",
        false => read.output.as_str(),
    };

    format!("{state}\nOutput:\n{output}")
}

fn missing(session: CommandSession) -> String {
    format!(
        "There is no session {session} in this chat: it ended, was stopped or was left alone too \
         long. Start the command again with interactive set."
    )
}

fn mac_error(error: MacError) -> String {
    match error {
        MacError::Stopped => "The user stopped Thingy on their Mac.".to_owned(),
        MacError::Lost(why) => format!(
            "The Mac did not answer ({why}). Thingy on the Mac may need an update for command \
             sessions. Tell the user in one line."
        ),
    }
}

/// `command_session`: reads, types into or stops a running session.
pub(crate) struct CommandSessionTool {
    pub(crate) place: Place,
}

#[async_trait]
impl Tool for CommandSessionTool {
    fn name(&self) -> &str {
        SESSION
    }

    fn description(&self) -> &str {
        "Use a command session started with interactive: true by run_command, on any \
         device. action read returns what it printed since the last read (waiting up \
         to wait_secs for something new), write types text and Enter into it and returns what \
         followed, stop ends it with everything it started. When prompting the user for a \
         password, 2FA code, API key or other secret, use ask_secret so they can type it without \
         pasting it in chat. Sessions end on their own after 10 minutes untouched."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "session": {
                    "type": "string",
                    "description": "The session, such as server-1 or mac-2."
                },
                "action": {
                    "type": "string",
                    "enum": ["read", "write", "stop"]
                },
                "text": {
                    "type": "string",
                    "description": "For write: the line to type, without the Enter."
                },
                "wait_secs": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": MAX_WAIT_SECS,
                    "description": "For read: how long to wait for new output. Default 5."
                }
            },
            "required": ["session", "action"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(MAX_WAIT_SECS + 2 * REPLY_MARGIN.as_secs())
    }

    fn humanize(&self, args: &Value) -> String {
        let session = args
            .get("session")
            .and_then(Value::as_str)
            .unwrap_or("a session");

        match args.get("action").and_then(Value::as_str) {
            Some("write") => format!("Typing into {session}"),
            Some("stop") => format!("Stopping {session}"),
            _ => format!("Reading {session}"),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let session = match session_arg(&ctx.args) {
            Ok(session) => session,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let done = match ctx.args.get("action").and_then(Value::as_str) {
            Some("read") => {
                let wait = ctx
                    .args
                    .get("wait_secs")
                    .and_then(Value::as_u64)
                    .unwrap_or(5);
                let wait = Duration::from_secs(wait.min(MAX_WAIT_SECS));
                keep_alive(&ctx, "Reading a command", self.place.read(session, wait)).await
            }
            Some("write") => match ctx.args.get("text").and_then(Value::as_str) {
                Some(text) => self.place.write(session, text).await,
                None => Err("Give the text to type.".to_owned()),
            },
            Some("stop") => self.place.stop(session).await,
            _ => Err("Give the action: read, write or stop.".to_owned()),
        };

        Ok(match done {
            Ok(said) => ToolResult::success(id, said),
            Err(reason) => ToolResult::failure(id, reason),
        })
    }
}

/// `ask_secret`: a card where the user types a secret for a session.
pub(crate) struct AskSecretTool {
    pub(crate) place: Place,
    pub(crate) run_id: String,
}

#[async_trait]
impl Tool for AskSecretTool {
    fn name(&self) -> &str {
        ASK_SECRET
    }

    fn description(&self) -> &str {
        "Ask the user for a password, 2FA or login code, API key, token or any other secret a \
         running command session wants on its input. The user sees a card with your prompt and \
         the session's exact command line, types the secret, and it goes straight to the \
         session's input with the terminal's echo off. You never see it: you get only whether \
         they entered it and its length. Call it once the command is waiting for the secret, \
         then read the session to see what happened. Only for a session the command itself \
         reads the secret from, never one that would print or store it (cat, echo, tee, a \
         shell, base64): the user sees the command and will refuse."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "session": {
                    "type": "string",
                    "description": "The running session that asked, such as server-1 or mac-2."
                },
                "prompt": {
                    "type": "string",
                    "description": "What to enter, shown on the card, such as \"Your Telegram 2FA password\"."
                }
            },
            "required": ["session", "prompt"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(SECRET_WAIT.as_secs() + REPLY_MARGIN.as_secs())
    }

    fn humanize(&self, args: &Value) -> String {
        match args.get("prompt").and_then(Value::as_str) {
            Some(prompt) => format!("Asking for {}", prompt.trim()),
            None => "Asking for a secret".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let session = match session_arg(&ctx.args) {
            Ok(session) => session,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let prompt = text(&ctx.args, "prompt").unwrap_or("A secret");
        let asked = keep_alive(
            &ctx,
            "Waiting for the user",
            self.place.app.ask_secret(
                &self.run_id,
                &self.place.owner,
                session,
                prompt,
                SECRET_WAIT,
            ),
        )
        .await;

        Ok(match asked {
            Ok(SecretOutcome::Entered { chars }) => ToolResult::success(
                id,
                format!(
                    "The user entered it ({chars} characters) and it went to {session}'s input. \
                     Read {session} to see what the command did with it."
                ),
            ),
            Ok(SecretOutcome::Cancelled) => ToolResult::failure(
                id,
                "The user cancelled: nothing was typed. Do not ask them to paste it in the chat.",
            ),
            Err(reason) => ToolResult::failure(id, reason),
        })
    }
}

fn session_arg(args: &Value) -> Result<CommandSession, String> {
    args.get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| "Give the session, such as server-1.".to_owned())?
        .parse()
}

/// Hides the secrets typed into `owner`'s server sessions from what every
/// tool of `registry` returns.
pub(crate) fn scrub(
    registry: &mut ToolRegistry,
    app: &Arc<App>,
    owner: &ChatKey,
    vault: &Arc<Vault>,
) {
    let tools: Vec<Arc<dyn Tool>> = registry
        .list()
        .into_iter()
        .filter_map(|name| registry.get(name).cloned())
        .collect();

    for tool in scrub_tools(tools, app, owner, vault) {
        registry.register(tool);
    }
}

/// [`scrub`] for a list of tools, such as an agent's.
pub(crate) fn scrub_tools(
    tools: Vec<Arc<dyn Tool>>,
    app: &Arc<App>,
    owner: &ChatKey,
    vault: &Arc<Vault>,
) -> Vec<Arc<dyn Tool>> {
    tools
        .into_iter()
        .map(|tool| {
            Arc::new(Scrubbed {
                tool,
                app: app.clone(),
                owner: owner.clone(),
                vault: vault.clone(),
            }) as Arc<dyn Tool>
        })
        .collect()
}

struct Scrubbed {
    tool: Arc<dyn Tool>,
    app: Arc<App>,
    owner: ChatKey,
    /// The user's saved secrets, hidden as `[SECRET:NAME]`.
    vault: Arc<Vault>,
}

#[async_trait]
impl Tool for Scrubbed {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, mut ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        // A saved secret's value never goes out in what a tool sends or keeps either.
        self.vault.hide_in(&mut ctx.args);
        let mut result = self.tool.execute(ctx).await?;
        let marks = self.vault.marks();
        let typed = self.app.terminals().secrets(&self.owner);

        if !typed.is_empty() || !marks.is_empty() {
            let scrub = Scrubber::named(
                marks
                    .iter()
                    .map(|(mark, value)| (mark.as_str(), value))
                    .chain(typed.iter().map(|secret| (thingy_terminal::MARK, secret))),
            );
            hide(&mut result, &scrub);
        }

        Ok(result)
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

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }

    fn deferred(&self) -> bool {
        self.tool.deferred()
    }

    fn namespace(&self) -> Option<&ToolNamespace> {
        self.tool.namespace()
    }

    fn supports_background(&self) -> bool {
        self.tool.supports_background()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }
}

/// Hides the secrets `scrub` knows from `result`'s text.
fn hide(result: &mut ToolResult, scrub: &Scrubber) {
    let (content, full_output) = match result {
        ToolResult::Success {
            content,
            full_output,
            ..
        }
        | ToolResult::Failure {
            content,
            full_output,
            ..
        } => (content, full_output),
        ToolResult::Interrupt { .. } => return,
    };

    for part in content.iter_mut() {
        if let ContentPart::Text { text } = part
            && let std::borrow::Cow::Owned(hidden) = scrub.scrub(text)
        {
            *text = hidden;
        }
    }

    if let Some(full) = full_output
        && let std::borrow::Cow::Owned(hidden) = scrub.scrub(full)
    {
        *full = hidden.into();
    }
}
