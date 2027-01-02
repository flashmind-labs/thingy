//! `run_command`: a shell command on a device (see [`super::devices`]). On
//! the server it runs in its container (`server_shell`); on the user's Mac it
//! runs through the desktop link with their login shell, instead of typing
//! into Terminal, where keystrokes can land in another window. Either way it
//! returns the exit code and the end of the output.
//!
//! It runs without asking: the user chose that. Only a run that another person's
//! text can speak through asks, see `tools::lasting`. [`ASKS_BEFORE_RUNNING`] is
//! the one switch that turns a card before every command on the Mac back on,
//! and a Homebrew install on the Mac asks every time. Both are outside the
//! user's rules, so neither Always nor a turn's Mac allow covers them.

pub(crate) mod command_secrets;
pub(crate) mod server_shell;
pub(crate) mod sessions;

use super::{
    connect::keep_alive,
    devices::{Devices, Need, Target},
};
use crate::{
    app::desktop::{MacError, ask_once},
    apps::permissions::{
        ApprovalPayload, Approved, Asker, CardAnswer, DENIED, SKIPPED,
        safety::{self, Risk},
    },
    protocol::{
        Approval, ApprovalField, SessionHost,
        desktop::{COMMAND_TIMEOUT_MAX_SECS, CommandRun, Reply, Request, SecretsProxy},
    },
};
use async_trait::async_trait;
use command_secrets::{Asking, CommandSecrets};
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use iroh::endpoint::Connection;
use serde_json::{Value, json};
use server_shell::Stopped;
use sessions::Place;
use std::{path::PathBuf, sync::Arc, time::Duration};

pub(crate) const NAME: &str = "run_command";
/// The tools it replaced, still in older chats.
pub(crate) const MAC_NAME: &str = "mac_run_command";
pub(crate) const SERVER_NAME: &str = "server_run_command";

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
/// The card's app and action for a Homebrew install on the Mac. The desktop
/// offers only Allow and Deny for an action starting "install ".
pub(crate) const BREW_APP: &str = "Homebrew";
pub(crate) const BREW_ACTION: &str = "install with Homebrew";

/// One call's arguments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) command: String,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) timeout_secs: u64,
    /// The device it runs on, as the model named it; `None` is the default.
    pub(crate) device: Option<String>,
    /// The user's secrets it runs with, by name.
    pub(crate) secrets: Vec<String>,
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
        let device = super::args::text(args, "device").map(str::to_owned);
        let mut secrets: Vec<String> = Vec::new();

        for name in args
            .get("secrets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = name
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or("Give secrets as a list of names, such as [\"GITHUB_TOKEN\"].")?;

            if !secrets.iter().any(|kept| kept == name) {
                secrets.push(name.to_owned());
            }
        }

        Ok(Self {
            command,
            cwd,
            timeout_secs,
            device,
            secrets,
        })
    }
}

impl Call {
    /// The card a command on the Mac asks on: a Homebrew install's, or any
    /// command's when [`ASKS_BEFORE_RUNNING`].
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

        let (app, action) = match installs_with_brew(&self.command) {
            true => (BREW_APP, BREW_ACTION),
            false => (APP_NAME, ACTION),
        };

        Approval {
            app: app.to_owned(),
            action: action.to_owned(),
            fields,
            arguments: String::new(),
        }
    }
}

/// Whether `command` installs something with Homebrew, which on the Mac asks
/// every time, as its own tool did.
pub(crate) fn installs_with_brew(command: &str) -> bool {
    command
        .split([';', '&', '|', '\n', '(', ')', '`'])
        .any(|part| {
            let mut words = part.split_whitespace().skip_while(|word| {
                word.contains('=') || matches!(*word, "sudo" | "env" | "command" | "exec")
            });
            let brew = words
                .next()
                .is_some_and(|word| word.rsplit('/').next() == Some("brew"));

            brew && words
                .find(|word| !word.starts_with('-'))
                .is_some_and(|word| matches!(word, "install" | "reinstall"))
        })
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
    devices: Arc<Devices>,
    /// The call the user just allowed, after a card.
    approved: Approved,
    /// Where `interactive` starts a session; `None` for an agent's calls.
    sessions: Option<Place>,
    /// The user's secrets commands may run with; `None` where they may not.
    secrets: Option<Arc<CommandSecrets>>,
    /// Whether a secret not allowed yet shows the user a card; without,
    /// as in a routine, it is refused.
    asks_for_secrets: bool,
    /// Waits for a card's answer in place of stopping the turn, for an agent's calls.
    asker: Option<Arc<dyn Asker>>,
    description: String,
}

impl RunCommandTool {
    pub(crate) fn new(devices: Arc<Devices>, approved: Approved, sessions: Option<Place>) -> Self {
        let description = format!(
            "Run a shell command on a device and read its exit code and the end of its stdout and \
             stderr. {} Use this whenever a task needs the command line: never open Terminal and \
             type into it, and never use it to type into or control other apps. Without \
             interactive it takes no input (pass flags such as -y) and runs for at most \
             timeout_secs (default 900, also the most), then everything it started is stopped; \
             send the output of anything left in the background to a file. With interactive: \
             true it starts in a terminal of its own with its input open and returns a session \
             such as server-1 or mac-1 and its first output: use command_session to read it and \
             type lines, and ask_secret when it asks for a password or code.",
            devices.describe(
                "run",
                "On the server it runs as root with bash -lc in /data/workspace (a relative cwd \
                 is inside it), and you fully own it: apt-get install -y, npm install -g, pip, \
                 services. Only /data survives a redeploy, so keep files, clones and installs \
                 under /data/workspace (npm -g already goes there). Node (npx), uv (uvx), Bun \
                 (bunx), git, python3, curl and jq are installed. Leave a service running with \
                 setsid nohup CMD > /data/workspace/CMD.log 2>&1 &.",
                "On the Mac it runs with the user's login zsh (.zprofile and .zshrc, so Homebrew \
                 is on PATH) in the home folder; a brew install there shows the user a card \
                 first. mdfind finds files fast.",
            )
        );

        Self {
            devices,
            approved,
            sessions,
            secrets: None,
            asks_for_secrets: false,
            asker: None,
            description,
        }
    }

    /// The tool for an agent: a call that asks waits for `asker`'s answer.
    pub(crate) fn waiting_for(mut self, asker: Arc<dyn Asker>) -> Self {
        self.asker = Some(asker);
        self
    }

    /// The tool, with `secrets` for commands; `asks` when a secret not
    /// allowed yet may show the user a card. Their names and hosts go in the
    /// description; their values never do.
    pub(crate) fn with_secrets(mut self, secrets: Arc<CommandSecrets>, asks: bool) -> Self {
        self.description.push_str(&format!(
            " secrets lists the user's secrets the command uses by name, on the server or the \
             Mac: each is in its environment as a placeholder that works only through Thingy's \
             proxy, and only for its hosts, over HTTPS, until the command ends. Never print, save or \
             send the variable anywhere else.{} The user's secrets: {}.",
            match asks {
                true if self.asker.is_some() => {
                    " One the user has not allowed yet asks them first; if they deny it, say so."
                }
                true => " A stdio MCP server can use them too: add it with mcp_add's secrets.",
                false => {
                    " Only a secret the user already allowed works here: if one is refused, \
                     say so in your answer."
                }
            },
            secrets.describe()
        ));
        self.secrets = Some(secrets);
        self.asks_for_secrets = asks;
        self
    }
}

#[async_trait]
impl Tool for RunCommandTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        let mut parameters = json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The command line, as typed in the device's shell."
                },
                "device": {
                    "type": "string",
                    "description": "Where to run it: a device's name, or mac for the user's Mac. Default the server."
                },
                "cwd": {
                    "type": "string",
                    "description": "The folder to run in, such as ~/Projects/site. Default /data/workspace on the server, the home folder on the Mac."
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
        });

        if self.secrets.is_some() {
            parameters["properties"]["secrets"] = json!({
                "type": "array",
                "items": { "type": "string" },
                "description": "Names of the user's secrets the command uses, such as GITHUB_TOKEN, from the list in this tool's description. Not with interactive."
            });
        }

        parameters
    }

    /// None when a card may wait inside the call: the command keeps its own limit.
    fn timeout_secs(&self) -> Option<u64> {
        match self.asker {
            Some(_) => None,
            None => Some(COMMAND_TIMEOUT_MAX_SECS + 2 * REPLY_MARGIN.as_secs()),
        }
    }

    fn humanize(&self, args: &Value) -> String {
        let place = self.devices.place(super::args::text(args, "device"));

        match args.get("command").and_then(Value::as_str) {
            Some(command) => format!("Running {} {place}", command.trim()),
            None => format!("Running a command {place}"),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let call = match Call::try_from(&ctx.args) {
            Ok(call) => call,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        Ok(
            match self.devices.resolve(call.device.as_deref(), Need::Act) {
                Ok(Target::Server) => self.on_server(&ctx, call).await,
                Ok(Target::Mac(desktop)) => self.on_mac(&ctx, desktop, call).await,
                Err(reason) => ToolResult::failure(id, reason),
            },
        )
    }
}

impl RunCommandTool {
    fn asking<'a>(&'a self, ctx: &'a ToolContext<'_>) -> Asking<'a> {
        Asking {
            approved: &self.approved,
            args: &ctx.args,
            asks: self.asks_for_secrets,
            asker: self.asker.as_deref(),
            cancel: ctx.cancel_token(),
        }
    }

    /// Waits for the user's yes on `call`'s own card, or the result to give instead.
    async fn ask(
        &self,
        ctx: &ToolContext<'_>,
        asker: &dyn Asker,
        call: &Call,
    ) -> Result<(), Box<ToolResult>> {
        let id = ctx.tool_call_id;
        let cancel = ctx.cancel_token();

        match asker.answer(id, call.card().into(), cancel).await {
            CardAnswer::Allowed { .. } | CardAnswer::Covered => Ok(()),
            CardAnswer::Denied => Err(Box::new(ToolResult::success(id, DENIED))),
            CardAnswer::Skipped => Err(Box::new(ToolResult::success(id, SKIPPED))),
        }
    }

    async fn on_server(&self, ctx: &ToolContext<'_>, call: Call) -> ToolResult {
        let id = ctx.tool_call_id;

        if let Some(reason) = server_shell::refuses_agent_browser(&call.command) {
            return ToolResult::failure(id, reason);
        }

        if interactive(&ctx.args) {
            if !call.secrets.is_empty() {
                return ToolResult::failure(
                    id,
                    "Secrets work only in a command that runs to its end: leave out interactive.",
                );
            }

            return self.start(id, SessionHost::Server, &call).await;
        }

        // Lives as long as the command runs here.
        let lease = match (&self.secrets, call.secrets.is_empty()) {
            (_, true) => None,
            (Some(secrets), false) => {
                match secrets
                    .lease(&call.secrets, &call.command, id, self.asking(ctx))
                    .await
                {
                    Ok(lease) => Some(lease),
                    Err(result) => return *result,
                }
            }
            (None, false) => {
                return ToolResult::failure(
                    id,
                    "Secrets are not available here. Run the command without them, or ask the \
                     user to run it in the chat.",
                );
            }
        };
        let env = lease.as_ref().map(|lease| lease.env()).unwrap_or_default();
        let cancel = ctx.cancel_token().clone();
        let ran = keep_alive(
            ctx,
            "Running a command on the server",
            server_shell::run(
                &call.command,
                call.cwd.as_deref(),
                call.timeout_secs,
                env,
                &cancel,
            ),
        )
        .await;

        let ran =
            ran.map(|(run, left)| {
                if let (Some(mut left), Some(place)) = (left, &self.sessions) {
                    place
                        .app
                        .terminals()
                        .running_until(&place.owner, &call.command, async move {
                            left.released().await
                        });
                }

                run
            });

        match ran {
            Ok(run) if run.timed_out => ToolResult::failure(id, report(&run)),
            Ok(run) => ToolResult::success(id, report(&run)),
            Err(Stopped::Cancelled) => {
                ToolResult::failure(id, "The turn was stopped, and the command with it.")
            }
            Err(Stopped::Failed(reason)) => ToolResult::failure(id, reason),
        }
    }

    async fn on_mac(&self, ctx: &ToolContext<'_>, desktop: &Connection, call: Call) -> ToolResult {
        let id = ctx.tool_call_id;
        let mac = self.devices.mac_label();

        if let Some(reason) = server_shell::refuses_agent_browser(&call.command) {
            return ToolResult::failure(id, reason);
        }

        if !call.secrets.is_empty() && interactive(&ctx.args) {
            return ToolResult::failure(
                id,
                "Secrets work only in a command that runs to its end: leave out interactive.",
            );
        }

        // Commands run without asking, but never ones that read the user's
        // secrets or change Thingy's settings.
        if let Some(Risk::Blocked(why)) = safety::command(&call.command) {
            log::info!("refused a command on the Mac: {why}");
            return ToolResult::failure(
                id,
                format!(
                    "Not run: {why}. Thingy never does this. Tell the user, and do not try \
                     another way."
                ),
            );
        }

        let asks = ASKS_BEFORE_RUNNING || installs_with_brew(&call.command);

        // One card per call: allowing the install must not allow a secret too.
        if asks && !call.secrets.is_empty() {
            return ToolResult::failure(
                id,
                "A Homebrew install does not take secrets: install first, then run the command \
                 that uses them.",
            );
        }

        if asks && self.approved.take(NAME, id, &ctx.args).is_none() {
            let Some(asker) = &self.asker else {
                return ToolResult::interrupt(
                    id,
                    Arc::new(ApprovalPayload {
                        approval: call.card(),
                    }),
                );
            };

            if let Err(result) = self.ask(ctx, asker.as_ref(), &call).await {
                return *result;
            }
        }

        if interactive(&ctx.args) {
            return self.start(id, SessionHost::Mac, &call).await;
        }

        let wait = Duration::from_secs(call.timeout_secs) + REPLY_MARGIN;
        let command = call.command.clone();

        // The lease and the tunnel live as long as the command runs there.
        let (request, _held) = match call.secrets.is_empty() {
            true => {
                let request = Request::RunCommand {
                    command: call.command,
                    cwd: call.cwd,
                    timeout_secs: call.timeout_secs,
                };
                (request, None)
            }
            false => {
                let Some(secrets) = &self.secrets else {
                    return ToolResult::failure(
                        id,
                        "Secrets are not available here. Run the command without them, or ask \
                         the user to run it in the chat.",
                    );
                };
                let lease = match secrets
                    .lease(&call.secrets, &call.command, id, self.asking(ctx))
                    .await
                {
                    Ok(lease) => lease,
                    Err(result) => return *result,
                };
                let tunnel = secrets.app.open_mac_tunnel(secrets.user.id(), lease.addr());
                let request = Request::RunWithSecrets {
                    command: call.command,
                    cwd: call.cwd,
                    timeout_secs: call.timeout_secs,
                    secrets: SecretsProxy {
                        tunnel: tunnel.key().clone(),
                        placeholders: lease.placeholders().clone(),
                        ca_pem: lease.ca_pem().to_owned(),
                    },
                };
                (request, Some((lease, tunnel)))
            }
        };
        let progress = format!("Running a command on {mac}");

        let reply = keep_alive(ctx, &progress, ask_once(desktop, &request, wait)).await;

        if let (Ok(Reply::Ran(run)), Some(place)) = (&reply, &self.sessions)
            && let Some(watch) = run.watch
        {
            sessions::follow_on_mac(place, desktop.clone(), &command, watch);
        }

        match reply {
            Ok(Reply::Ran(run)) if run.timed_out => ToolResult::failure(id, report(&run)),
            Ok(Reply::Ran(run)) => ToolResult::success(id, report(&run)),
            Ok(Reply::Failed { reason, .. }) => ToolResult::failure(id, reason),
            Ok(other) => {
                ToolResult::failure(id, format!("{mac} gave an unexpected answer: {other:?}."))
            }
            Err(MacError::Stopped) => ToolResult::failure(
                id,
                format!("The user stopped Thingy on {mac}, so the command did not run."),
            ),
            Err(MacError::Lost(why)) => ToolResult::failure(
                id,
                format!(
                    "The command did not finish on {mac} ({why}). Thingy on the Mac may need an \
                     update to run commands. Tell the user in one line, and do not type the \
                     command into Terminal instead."
                ),
            ),
        }
    }

    /// Starts `call` as a session on `host`.
    async fn start(&self, id: &str, host: SessionHost, call: &Call) -> ToolResult {
        let started = match &self.sessions {
            Some(place) => place.start(host, call).await,
            None => Err("Interactive commands are not available here.".to_owned()),
        };

        match started {
            Ok(said) => ToolResult::success(id, said),
            Err(reason) => ToolResult::failure(id, reason),
        }
    }
}
