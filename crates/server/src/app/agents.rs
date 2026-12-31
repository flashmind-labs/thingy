//! The agents a chat turn spawns for parallel parts of its work: `spawn_agent`, the user's
//! answers to their calls that ask, and stopping one.
//!
//! An agent runs inside its `spawn_agent` call, so the turn waits for every agent it spawned in
//! one reply and reads their summaries as the calls' results. It has the turn's app tools under
//! the same rules, and commands and files on the same devices: a call that asks shows its card
//! in the turn and waits for the answer while the other agents go on. Stopping the turn stops
//! its agents.

use super::TurnKind;
use super::{App, device::Parked, terminals::ChatKey};
use crate::agent::metering::{as_agent, for_job};
use crate::protocol::AgentName;
use crate::{
    account::user::User,
    agent::{
        live::{LiveRun, SteerMessage},
        steps::{MAX_TOOL_OUTPUT, Scripted},
        subagents::{Busy, Decision, Ended, Failure, Kind, Pool, Spec, Watch},
    },
    apps::bound,
    apps::permissions::{
        self, Approved, Asked, Asker, Card, CardAnswer, Rules, ServerHints, ToolSlug,
    },
    apps::shelf,
    config::RoleModel,
    lock,
    protocol::{Approval, ApprovalDecision, Run, RunEvent, SPAWN_AGENT, Steered, agent_step_id},
    tools::{
        self, Devices,
        command_secrets::{AllowFor, CommandSecrets, Vault},
        files,
        js::{self, Follow},
        lasting::{self, Guard},
        usage::{Spent, UsageTool},
    },
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    types::{
        AgentEvent, ProviderPreferences, ToolCall,
        event::Source,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use futures::FutureExt;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use thingy_proto::owner::Owner;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// What an agent is. It sets no limits of its own: the turn's own limits and Stop end it.
const KIND: Kind = Kind {
    name: "chat_agent",
    instructions: include_str!("../../prompts/agent.md"),
    max_tokens: None,
};

/// How often a running agent tells the turn it is still working, so a long model call or a
/// card waiting for the user does not count as a stalled turn.
const HEARTBEAT: Duration = Duration::from_secs(30);

/// The most of each of its calls' results an agent's step keeps for the chat to show.
const STEP_OUTPUT_CHARS: usize = 400;

/// The most of a call's line kept when the agent's record is too long: a command's line holds
/// the whole script it ran.
const STEP_LINE_CHARS: usize = 160;

/// Tools whose results the apps draw as files or pictures sent to the user, kept whole.
const SENDS_TO_USER: &[&str] = &[files::NAME, tools::file::NAME, tools::SEND_IMAGE];

/// The result of an agent the user stopped.
const STOPPED: &str = "Stopped by the user before it finished.";

/// Agents' calls waiting for the user, and the running agents, by run.
#[derive(Default)]
pub(crate) struct Agents {
    /// Calls waiting for the user's answer, by call id.
    asks: Mutex<HashMap<String, Waiting>>,
    /// What stops each running agent, by run id and `spawn_agent` call id.
    stops: Mutex<HashMap<(String, String), CancellationToken>>,
}

/// A call of an agent waiting for the user.
struct Waiting {
    user: String,
    run: Run,
    answer: oneshot::Sender<Answered>,
}

/// How the user answered an agent's call.
#[derive(Debug, Clone, Copy)]
enum Answered {
    /// On the card.
    Decided {
        decision: ApprovalDecision,
        for_session: bool,
    },
    /// They sent a message into the turn instead, which denies it.
    Steered,
}

impl App {
    /// Answers `user`'s agent call `query_id` that waits in a running turn, returning the turn's
    /// run; `None` when no agent's call waits on it.
    pub(crate) fn answer_agent_call(
        &self,
        user: &str,
        query_id: &str,
        decision: ApprovalDecision,
        for_session: bool,
    ) -> Option<Run> {
        let waiting = {
            let mut asks = lock(&self.agents.asks);
            match asks.get(query_id) {
                Some(waiting) if waiting.user == user => asks.remove(query_id),
                _ => None,
            }
        }?;
        let answered = Answered::Decided {
            decision,
            for_session,
        };
        // The agent may have stopped meanwhile; the run is the answer either way.
        let _ = waiting.answer.send(answered);
        Some(waiting.run)
    }

    /// Sends `message` into run `run_id` of `user`, which `live` follows, and answers once the
    /// run takes it, or `Ended` when it ended first. A card that waits for the user settles: a
    /// choice takes the message as its answer, an agent's call is denied.
    pub(crate) async fn steer(
        &self,
        user: &str,
        run_id: &str,
        live: &LiveRun,
        message: SteerMessage,
    ) -> Steered {
        // The choice card takes only words, so pictures and files go into the turn as well.
        let answered = self.answer_choice_with_message(user, run_id, &message.text);

        if answered && !message.carries() {
            return Steered::Taken {};
        }

        let taken = self.steer_denying(user, run_id, live, message);
        taken.await.unwrap_or(Steered::Ended {})
    }

    /// Sends `message` into run `run_id` of `user`, which `live` follows, and denies every
    /// agent call of the run that waits for the user, in one step: an answer on a card that
    /// comes at the same time finds its call either answered or still waiting, never both.
    /// While the message waits for the turn to take it, the run's agents ask no more.
    pub(crate) fn steer_denying(
        &self,
        user: &str,
        run_id: &str,
        live: &LiveRun,
        message: SteerMessage,
    ) -> oneshot::Receiver<Steered> {
        let (taken, denied) = {
            let mut asks = lock(&self.agents.asks);
            let taken = live.steer(message);
            let ids: Vec<String> = asks
                .iter()
                .filter(|(_, waiting)| waiting.user == user && waiting.run.id == run_id)
                .map(|(id, _)| id.clone())
                .collect();
            let denied: Vec<Waiting> = ids.iter().filter_map(|id| asks.remove(id)).collect();
            (taken, denied)
        };

        for waiting in denied {
            let _ = waiting.answer.send(Answered::Steered);
        }

        taken
    }

    /// Stops the agent of call `agent` in run `run`; `false` when none runs.
    pub(crate) fn stop_agent(&self, run: &str, agent: &str) -> bool {
        let key = (run.to_owned(), agent.to_owned());

        match lock(&self.agents.stops).get(&key) {
            Some(stop) => {
                stop.cancel();
                true
            }
            None => false,
        }
    }
}

/// What a turn's agents may use, besides the web tools each gets fresh.
pub(super) struct Toolkit {
    /// The turn's app tools before its rules and its bound on calls at once were put on them.
    pub(super) app_tools: Vec<Arc<dyn Tool>>,
    /// The apps and added servers those tools belong to.
    pub(super) groups: Vec<shelf::Group>,
    /// The devices commands and files work on.
    pub(super) devices: Arc<Devices>,
    /// Makes the run's calls ask when another person's text can speak through it.
    pub(super) guard: Arc<Guard>,
    /// Whether some device runs commands.
    pub(super) commands: bool,
    pub(super) secrets: Option<Arc<CommandSecrets>>,
    /// Whether saves on the Mac run without asking.
    pub(super) saves_free: bool,
    /// Whose secrets, saved or typed into the chat's sessions, no tool shows.
    pub(super) owner: ChatKey,
    pub(super) vault: Arc<Vault>,
    pub(super) rules: Rules,
    pub(super) hinted: HashSet<ToolSlug>,
    pub(super) said: ServerHints,
    /// Tools that only read or never ask: search, memory recall, pictures.
    pub(super) plain: Vec<Arc<dyn Tool>>,
    /// The Firecrawl key, and whether the user's Chrome reads sites that block it.
    pub(super) firecrawl: Option<(String, bool)>,
}

/// The turn agents run in, shared by its `spawn_agent` calls.
pub(super) struct Turn {
    app: Arc<App>,
    user: Arc<User>,
    run: Run,
    chat: Uuid,
    live: Arc<LiveRun>,
    toolkit: Toolkit,
    /// The turn's own model, and a cheaper one the call may pick.
    model: Choice,
    cheaper: Option<Choice>,
    /// Shows one card at a time: a second call that asks waits for the first answer.
    cards: Owner<()>,
    /// Actions the user allowed for the rest of the chat or always while the turn ran.
    allowed: Mutex<HashMap<String, AllowFor>>,
    /// What each agent did, by `spawn_agent` call id.
    records: Mutex<HashMap<String, Record>>,
    /// What each agent's model calls used, by `spawn_agent` call id.
    spent: Mutex<HashMap<String, Arc<Mutex<Spent>>>>,
}

/// A model an agent runs on.
#[derive(Clone)]
pub(super) struct Choice {
    pub(super) model: RoleModel,
    pub(super) routing: Option<ProviderPreferences>,
}

/// Where a turn runs.
pub(super) struct Place {
    pub(super) user: Arc<User>,
    pub(super) run: Run,
    pub(super) chat: Uuid,
    pub(super) live: Arc<LiveRun>,
}

impl Turn {
    pub(super) fn new(
        app: Arc<App>,
        place: Place,
        toolkit: Toolkit,
        model: Choice,
        cheaper: Option<Choice>,
    ) -> Arc<Self> {
        let Place {
            user,
            run,
            chat,
            live,
        } = place;
        Arc::new(Self {
            app,
            user,
            run,
            chat,
            live,
            toolkit,
            model,
            cheaper,
            cards: Owner::new(),
            allowed: Mutex::default(),
            records: Mutex::default(),
            spent: Mutex::default(),
        })
    }

    /// The model a `spawn_agent` call with `args` runs on.
    fn choice(&self, args: &Value) -> &Choice {
        match args.get("model").and_then(Value::as_str) {
            Some("cheaper") => self.cheaper.as_ref().unwrap_or(&self.model),
            _ => &self.model,
        }
    }

    /// What the chat shows of the agent `spawn_agent` call `call_id` starts.
    pub(super) fn started(&self, call_id: &str, args: &Value) -> Option<RunEvent> {
        let task = args.get("task").and_then(Value::as_str)?.trim();

        (!task.is_empty()).then(|| RunEvent::AgentStarted {
            call_id: call_id.to_owned(),
            model: self.choice(args).model.model.name().to_owned(),
            task: task.to_owned(),
        })
    }

    /// The tool the turn's model spawns agents with.
    pub(super) fn tool(self: &Arc<Self>) -> Arc<dyn Tool> {
        Arc::new(SpawnAgentTool { turn: self.clone() })
    }

    /// The tool Thingy uses to delegate work to one of the user's custom bots.
    pub(super) fn call_bot_tool(self: &Arc<Self>) -> Arc<dyn Tool> {
        Arc::new(CallBotTool { turn: self.clone() })
    }

    /// What the chat shows for call `call_id`, when it spawned an agent: its task, how it ended
    /// and its own calls, as JSON the apps draw. The model reads only the summary.
    pub(super) fn shown(&self, call_id: &str) -> Option<String> {
        lock(&self.records).get(call_id).map(Record::shown)
    }

    /// The tools one agent gets: the turn's, with app calls that ask waiting for the user.
    fn tools_for(self: &Arc<Self>, agent: &str) -> Vec<Arc<dyn Tool>> {
        let toolkit = &self.toolkit;
        let asker = Arc::new(AgentAsker {
            turn: self.clone(),
            agent: Some(agent.to_owned()),
        });
        let readers = permissions::read_unasked(
            &toolkit.app_tools,
            &toolkit.rules,
            &toolkit.hinted,
            &toolkit.said,
        );
        let mut app_tools = bound::wrap(toolkit.app_tools.clone());
        app_tools.push(self.send_file(asker.clone()));
        let tools = permissions::guard_asking(
            app_tools,
            toolkit.rules.clone(),
            &toolkit.hinted,
            &toolkit.said,
            asker.clone(),
            toolkit.guard.clone(),
        );
        let tools = self.guarded(tools, &readers, &asker);
        let mut tools = shelf::for_agent(tools, toolkit.groups.clone());
        let mut own = toolkit.plain.clone();

        if let Some((key, chrome)) = &toolkit.firecrawl {
            own.extend(super::run::web_tools(key, *chrome));
        }

        tools.extend(self.guarded(own, &[], &asker));
        tools.extend(self.run_command(asker));

        self.finish_tools(agent, &mut tools);
        tools
    }

    /// `tools` of one agent, asking before a web address where another person's text can speak.
    fn guarded(
        &self,
        tools: Vec<Arc<dyn Tool>>,
        readers: &[String],
        asker: &Arc<AgentAsker>,
    ) -> Vec<Arc<dyn Tool>> {
        let asker: Arc<dyn Asker> = asker.clone();
        self.toolkit.guard.for_agent_tools(tools, readers, &asker)
    }

    /// `send_file` for one agent.
    fn send_file(&self, asker: Arc<AgentAsker>) -> Arc<dyn Tool> {
        let toolkit = &self.toolkit;
        let approved = Approved::default();
        let tool = tools::SendFileTool::new(
            self.user.clone(),
            self.chat,
            toolkit.devices.clone(),
            approved.clone(),
            toolkit.saves_free,
        );
        let tool = Arc::new(tool.waiting_for(asker.clone()));
        self.scrubbed(toolkit.guard.for_agent(tool, asker, approved))
    }

    /// `run_command` for one agent, when some device runs commands.
    fn run_command(&self, asker: Arc<AgentAsker>) -> Option<Arc<dyn Tool>> {
        let toolkit = &self.toolkit;

        if !toolkit.commands {
            return None;
        }

        let approved = Approved::default();
        let mut tool = tools::RunCommandTool::new(toolkit.devices.clone(), approved.clone(), None)
            .waiting_for(asker.clone());

        if let Some(secrets) = &toolkit.secrets {
            tool = tool.with_secrets(secrets.clone(), true);
        }

        Some(self.scrubbed(toolkit.guard.for_agent(Arc::new(tool), asker, approved)))
    }

    /// `tool`, hiding the user's secrets from the agent as from the turn.
    fn scrubbed(&self, tool: Arc<dyn Tool>) -> Arc<dyn Tool> {
        let Toolkit { owner, vault, .. } = &self.toolkit;
        tools::sessions::scrub_tools(vec![tool], &self.app, owner, vault).remove(0)
    }

    /// Adds what every agent has to `tools`, its other ones: its usage, and `js` over them all.
    fn finish_tools(self: &Arc<Self>, agent: &str, tools: &mut Vec<Arc<dyn Tool>>) {
        tools.push(Arc::new(UsageTool {
            store: self.app.store.clone(),
            chat: self.chat,
            run: self.run.id.clone(),
            agent: Some(self.spent(agent)),
        }));
        let follow = Arc::new(AgentScript {
            turn: self.clone(),
            agent: agent.to_owned(),
        });
        tools.push(self.scrubbed(js::for_agent(tools, follow)));
    }

    fn spent(&self, agent: &str) -> Arc<Mutex<Spent>> {
        lock(&self.spent)
            .entry(agent.to_owned())
            .or_default()
            .clone()
    }

    /// Asks the user about calls of the turn's own that wait for the answer, such as those of
    /// its scripts.
    pub(super) fn script_asker(self: &Arc<Self>) -> Arc<dyn Asker> {
        Arc::new(AgentAsker {
            turn: self.clone(),
            agent: None,
        })
    }

    fn record(&self, agent: &str, change: impl FnOnce(&mut Record)) {
        if let Some(record) = lock(&self.records).get_mut(agent) {
            change(record);
        }
    }

    /// Shows an agent's event in the turn and keeps its calls for the chat.
    fn follow(&self, agent: &str, event: AgentEvent) {
        match event {
            AgentEvent::ToolStart {
                name,
                id,
                humanized,
                arguments,
            } => {
                lock(&self.spent(agent)).end_call();
                self.step_started(agent, &id, name, humanized, &arguments);
            }
            AgentEvent::ToolResult {
                name,
                id,
                output,
                success,
                ..
            } => self.step_ended(agent, &id, name, output, success),
            AgentEvent::Usage(usage) => lock(&self.spent(agent)).report(usage),
            _ => {}
        }
    }

    fn step_started(
        &self,
        agent: &str,
        id: &str,
        name: String,
        description: String,
        arguments: &Value,
    ) {
        let call_id = agent_step_id(agent, id);
        self.record(agent, |record| {
            record.steps.push(Step {
                call_id: call_id.clone(),
                name: name.clone(),
                description: description.clone(),
                output: String::new(),
                state: StepState::Running,
            });
        });
        self.live
            .tool_started(name, call_id, description, arguments);
    }

    fn step_ended(&self, agent: &str, id: &str, name: String, output: String, success: bool) {
        let call_id = agent_step_id(agent, id);
        self.record(agent, |record| {
            if let Some(step) = record.steps.iter_mut().find(|s| s.call_id == call_id) {
                step.output = kept_output(&name, &output);
                step.state = if success {
                    StepState::Done
                } else {
                    StepState::Failed
                };
            }
        });
        self.live.push(RunEvent::ToolResult {
            name,
            call_id,
            output,
            success,
        });
    }
}

/// Shows the calls an agent's scripts make as the agent's own.
struct AgentScript {
    turn: Arc<Turn>,
    agent: String,
}

impl Follow for AgentScript {
    fn started(&self, call: &ToolCall, description: String) {
        self.turn.step_started(
            &self.agent,
            &call.id,
            call.name.clone(),
            description,
            &call.arguments,
        );
    }

    fn ended(&self, call: &ToolCall, result: &ToolResult) {
        self.turn.step_ended(
            &self.agent,
            &call.id,
            call.name.clone(),
            result.output(),
            result.is_success(),
        );
    }
}

/// The calls the scripts of the turn's own `js` made: shown live as the turn's calls, and kept
/// for what reads the turn's calls once it ends.
pub(super) struct TurnScripts {
    pub(super) live: Option<Arc<LiveRun>>,
    /// The turn's agents, which a script may start too.
    pub(super) agents: Option<Arc<Turn>>,
    ended: Mutex<Vec<ScriptCall>>,
}

/// A call a script of the turn made.
pub(super) struct ScriptCall {
    pub(super) made: Scripted,
    pub(super) success: bool,
    pub(super) sources: Vec<Source>,
}

impl TurnScripts {
    pub(super) fn new(live: Option<Arc<LiveRun>>, agents: Option<Arc<Turn>>) -> Self {
        Self {
            live,
            agents,
            ended: Mutex::default(),
        }
    }

    /// The calls that ended since the last take.
    pub(super) fn take(&self) -> Vec<ScriptCall> {
        std::mem::take(&mut *lock(&self.ended))
    }

    fn push(&self, event: RunEvent) {
        if let Some(live) = &self.live {
            live.push(event);
        }
    }
}

impl Follow for TurnScripts {
    fn started(&self, call: &ToolCall, description: String) {
        if let Some(live) = &self.live {
            live.tool_started(
                call.name.clone(),
                call.id.clone(),
                description,
                &call.arguments,
            );
        }

        if call.name == SPAWN_AGENT
            && let Some(started) = self
                .agents
                .as_ref()
                .and_then(|agents| agents.started(&call.id, &call.arguments))
        {
            self.push(started);
        }
    }

    fn ended(&self, call: &ToolCall, result: &ToolResult) {
        let success = result.is_success();
        // As for the turn's own calls, an agent's step shows what it did.
        let output = self
            .agents
            .as_ref()
            .filter(|_| call.name == SPAWN_AGENT || call.name == tools::bots::CALL)
            .and_then(|agents| agents.shown(&call.id))
            .unwrap_or_else(|| result.output());
        self.push(RunEvent::ToolResult {
            name: call.name.clone(),
            call_id: call.id.clone(),
            output: output.clone(),
            success,
        });
        lock(&self.ended).push(ScriptCall {
            made: Scripted {
                call: call.clone(),
                output,
            },
            success,
            sources: result.sources().to_vec(),
        });
    }
}

/// What the chat keeps of a call's result: files sent to the user whole, the rest cut short.
fn kept_output(name: &str, output: &str) -> String {
    if SENDS_TO_USER.contains(&name) {
        return output.to_owned();
    }

    cut(output, STEP_OUTPUT_CHARS)
}

/// The first `chars` characters of `text`, marked when that is not all of it.
fn cut(text: &str, chars: usize) -> String {
    let mut kept: String = text.chars().take(chars).collect();

    if kept.len() < text.len() {
        kept.push_str("...");
    }

    kept
}

/// What one agent did, for the chat.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Record {
    task: String,
    /// A few words that name the task, for the agent's row.
    title: String,
    model: String,
    /// How long it ran, once it ended.
    ms: Option<u64>,
    status: Status,
    /// Its last reply, or why it ended without one.
    summary: String,
    steps: Vec<Step>,
    /// How many of its first calls `steps` leaves out, for size.
    dropped: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Running,
    Done,
    Failed,
    Stopped,
}

/// One call an agent made.
#[derive(Debug, Clone, Serialize)]
struct Step {
    /// `agent_step_id` of the agent's call, as the turn streamed it.
    call_id: String,
    name: String,
    description: String,
    output: String,
    state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepState {
    Running,
    Done,
    Failed,
}

impl Record {
    /// The record as the apps read it, kept under the size a saved step holds: long lines are
    /// cut first, then go the results of calls that sent nothing to the user, then the oldest
    /// calls, which stay counted.
    fn shown(&self) -> String {
        let mut record = self.clone();

        for step in &mut record.steps {
            if step.state == StepState::Running {
                step.state = StepState::Failed;
            }
        }

        let mut shown = record.to_json();

        if shown.len() > MAX_TOOL_OUTPUT {
            for step in &mut record.steps {
                step.description = cut(&step.description, STEP_LINE_CHARS);
            }

            shown = record.to_json();
        }

        if shown.len() > MAX_TOOL_OUTPUT {
            for step in &mut record.steps {
                if !SENDS_TO_USER.contains(&step.name.as_str()) {
                    step.output.clear();
                }
            }

            shown = record.to_json();
        }

        while shown.len() > MAX_TOOL_OUTPUT && !record.steps.is_empty() {
            record.steps.remove(0);
            record.dropped += 1;
            shown = record.to_json();
        }

        if shown.len() > MAX_TOOL_OUTPUT {
            record.summary = record.summary.chars().take(STEP_OUTPUT_CHARS).collect();
            shown = record.to_json();
        }

        shown
    }

    fn to_json(&self) -> String {
        json!({
            "type": "agent",
            "task": self.task,
            "title": self.title,
            "model": self.model,
            "ms": self.ms,
            "status": self.status,
            "summary": self.summary,
            "steps": self.steps,
            "dropped": self.dropped,
        })
        .to_string()
    }

    /// What the files it sent the user were, for the turn's model.
    fn sent(&self) -> Vec<&str> {
        self.steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .filter(|step| SENDS_TO_USER.contains(&step.name.as_str()))
            .map(|step| step.description.as_str())
            .collect()
    }
}

/// The most characters an agent's title keeps.
const TITLE_CHARS: usize = 60;

/// The title of a `spawn_agent` call, or the start of its task when it gave none.
fn title(args: &Value) -> String {
    let line = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .and_then(|text| text.trim().lines().next())
            .filter(|line| !line.is_empty())
    };

    line("title")
        .or_else(|| line("task"))
        .unwrap_or_default()
        .chars()
        .take(TITLE_CHARS)
        .collect()
}

/// Spawns one agent for a task and returns its summary once it ends.
struct SpawnAgentTool {
    turn: Arc<Turn>,
}

impl SpawnAgentTool {
    fn description(&self) -> &'static str {
        "Starts an agent on one self-contained part of the work, with your tools and the user's \
         apps, and returns its summary when it ends. Several calls in one reply run at the same \
         time; you get every summary together. The agent knows nothing of this chat: give it \
         everything it needs in `task`. Its actions that ask the user still ask."
    }
}

#[async_trait]
impl Tool for SpawnAgentTool {
    fn name(&self) -> &str {
        SPAWN_AGENT
    }

    fn description(&self) -> &str {
        SpawnAgentTool::description(self)
    }

    fn parameters(&self) -> Value {
        let mut properties = json!({
            "title": {
                "type": "string",
                "maxLength": TITLE_CHARS,
                "description": "Three to six words that name the task, shown to the user."
            },
            "task": {
                "type": "string",
                "description": "The whole task: what to do, on which items, what to leave \
                    alone, and what to report back. The agent sees nothing else."
            }
        });

        if self.turn.cheaper.is_some() {
            properties["model"] = json!({
                "type": "string",
                "enum": ["same", "cheaper"],
                "description": "`cheaper` runs it on a cheaper model, for simple, mechanical \
                    work. Leave it out to use your own."
            });
        }

        json!({
            "type": "object",
            "properties": properties,
            "required": ["title", "task"],
            "additionalProperties": false
        })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, args: &Value) -> String {
        title(args)
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let Some(task) = ctx
            .args
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|task| !task.is_empty())
        else {
            return Ok(ToolResult::failure(
                call,
                "Bad arguments: `task` is required.",
            ));
        };
        let turn = &self.turn;
        let choice = turn.choice(&ctx.args).clone();
        let stop = ctx.child_token();
        let running = Running::start(turn, call, &stop);
        lock(&turn.records).insert(
            call.to_owned(),
            Record {
                task: task.to_owned(),
                title: title(&ctx.args),
                model: choice.model.model.name().to_owned(),
                ms: None,
                status: Status::Running,
                summary: String::new(),
                steps: Vec::new(),
                dropped: 0,
            },
        );

        let began = Instant::now();
        let ended = self.run(&ctx, task, choice, &stop).await;

        drop(running);
        // Stopped with the turn rather than by itself: the turn says so.
        let turn_stopped = ctx.cancel_token().is_cancelled();
        let (status, result) = match ended {
            Ok(summary) => (Status::Done, ToolResult::success(call, summary)),
            Err(Failure::Cancelled) if !turn_stopped => {
                (Status::Stopped, ToolResult::success(call, STOPPED))
            }
            Err(Failure::Cancelled) => (Status::Stopped, ToolResult::failure(call, STOPPED)),
            Err(failure) => (
                Status::Failed,
                ToolResult::failure(call, format!("The agent {failure}.")),
            ),
        };
        let summary = result.output();
        let mut sent = Vec::new();
        turn.record(call, |record| {
            record.status = status;
            record.ms = u64::try_from(began.elapsed().as_millis()).ok();
            record.summary = summary.clone();
            sent = record.sent().into_iter().map(str::to_owned).collect();
        });

        if sent.is_empty() {
            return Ok(result);
        }
        // The files it sent are already in the chat: the turn's model hears of them.
        let output = format!(
            "{summary}\n\nIt sent the user: {}. They are in the chat already.",
            sent.join("; ")
        );
        Ok(if result.is_success() {
            ToolResult::success(call, output)
        } else {
            ToolResult::failure(call, output)
        })
    }
}

impl SpawnAgentTool {
    /// Runs the agent until it ends, showing its calls in the turn; its last reply.
    async fn run(
        &self,
        ctx: &ToolContext<'_>,
        task: &str,
        choice: Choice,
        stop: &CancellationToken,
    ) -> Result<String, Failure> {
        let turn = &self.turn;
        let agent = ctx.tool_call_id;
        let held = match turn
            .app
            .subagents
            .hold(Pool::Chat, turn.user.id(), stop)
            .await
        {
            Ok(held) => held,
            Err(Busy) => return Err(Failure::Cancelled),
        };
        let (events, mut received) = mpsc::unbounded_channel();
        let today = turn.user.today().await;
        let spec = Spec {
            kind: &KIND,
            model: choice.model,
            routing: choice.routing,
            tools: turn.tools_for(agent),
            decisions: Vec::<Decision<()>>::new(),
            task: task.to_owned(),
            context: Some(format!("Today is {today}.")),
            watch: Some(Watch {
                cancel: stop.clone(),
                events: Some(events),
            }),
            gate: None,
        };
        let running = as_agent(
            AgentName::SubAgent,
            for_job(
                TurnKind::SubAgents.into(),
                turn.app.subagents.run_or_reply(turn.user.id(), spec),
            ),
        );
        tokio::pin!(running);
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        let ended = loop {
            tokio::select! {
                ended = &mut running => break ended,
                Some(event) = received.recv() => {
                    turn.follow(agent, event);
                    ctx.progress("");
                }
                _ = heartbeat.tick() => ctx.progress(""),
            }
        };

        while let Ok(event) = received.try_recv() {
            turn.follow(agent, event);
        }

        drop(held);

        match ended? {
            Ended::Replied(reply) if reply.trim().is_empty() => {
                Ok("The agent ended without a summary.".to_owned())
            }
            Ended::Replied(reply) => Ok(reply),
            Ended::Decided(()) => Ok(String::new()),
        }
    }
}

/// What a delegated custom bot is; its persona and instructions come in its context.
const BOT_KIND: Kind = Kind {
    name: "custom_bot",
    instructions: "You are a custom bot delegated a task by Thingy. Follow the bot persona \
        and instructions in your context strictly. Use only the tools given to you, claim an \
        action only after a tool confirms it, and return a clear, concise result.",
    max_tokens: None,
};

/// Delegates a task to one of the user's enabled custom bots with that bot's scoped tools.
struct CallBotTool {
    turn: Arc<Turn>,
}

#[async_trait]
impl Tool for CallBotTool {
    fn name(&self) -> &str {
        tools::bots::CALL
    }

    fn description(&self) -> &str {
        "Delegate a task to one of the user's enabled custom bots by id or name. The bot runs \
         with its own persona, optional model override, and only its configured apps, MCP \
         servers, and built-in tools. Give it everything it needs in `task`."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "bot": {
                    "type": "string",
                    "minLength": 1,
                    "description": "The bot's id or name."
                },
                "task": {
                    "type": "string",
                    "minLength": 1,
                    "description": "Complete task for the bot, including what to check or do and what to return."
                }
            },
            "required": ["bot", "task"],
            "additionalProperties": false
        })
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, args: &Value) -> String {
        let bot = args
            .get("bot")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match bot {
            Some(name) => format!("Asking bot {name}"),
            None => "Asking custom bot".to_owned(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let call = ctx.tool_call_id;
        let Some(bot_ref) = ctx
            .args
            .get("bot")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(ToolResult::failure(
                call,
                "Bad arguments: `bot` is required.",
            ));
        };
        let Some(task) = ctx
            .args
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(ToolResult::failure(
                call,
                "Bad arguments: `task` is required.",
            ));
        };

        let turn = &self.turn;
        let Some(bot) = turn.user.find_bot(bot_ref).await? else {
            return Ok(ToolResult::failure(
                call,
                format!("Custom bot '{bot_ref}' not found."),
            ));
        };

        if !bot.enabled {
            return Ok(ToolResult::failure(
                call,
                format!("Custom bot '{}' is currently disabled.", bot.name),
            ));
        }

        let choice = match bot.model.as_deref().and_then(|id| turn.app.models.find(id)) {
            Some(model) => Choice {
                routing: turn.app.routing_for(model),
                model: RoleModel {
                    model: model.clone(),
                    thinking: turn.model.model.thinking,
                },
            },
            None => turn.model.clone(),
        };

        let allowed_apps: HashSet<String> = bot.apps.iter().cloned().collect();
        let allowed_mcps: HashSet<String> = bot.mcp_servers.iter().cloned().collect();
        let (composio, mcp) = tokio::join!(
            turn.user.app_tools_for(Some(&allowed_apps)),
            turn.user
                .mcp_tools_for(Some(&allowed_apps), Some(&allowed_mcps)),
        );
        let chat_files = crate::apps::kept::ChatFiles {
            user: turn.user.clone(),
            chat: turn.chat,
        };
        let app_tools: Vec<Arc<dyn Tool>> = composio.tools.into_iter().chain(mcp.tools).collect();
        let mut said = mcp.said;
        said.extend(composio.said);
        let rules = &turn.toolkit.rules;
        let readers = permissions::read_unasked(&app_tools, rules, &composio.hinted, &said);
        let mut app_tools = bound::wrap(crate::apps::kept::wrap(
            crate::apps::markdown::wrap(app_tools),
            &chat_files,
        ));

        let asker = Arc::new(AgentAsker {
            turn: turn.clone(),
            agent: Some(call.to_owned()),
        });

        if bot.has_builtin(crate::store::BotTool::Files) {
            app_tools.push(turn.send_file(asker.clone()));
        }

        let scoped_tools = permissions::guard_asking(
            app_tools,
            rules.clone(),
            &composio.hinted,
            &said,
            asker.clone(),
            turn.toolkit.guard.clone(),
        );
        let groups = composio.groups.into_iter().chain(mcp.groups).collect();
        let scoped_tools = turn.guarded(scoped_tools, &readers, &asker);
        let mut scoped_tools = shelf::for_agent(scoped_tools, groups);
        let mut own = Vec::new();

        for tool in &turn.toolkit.plain {
            let allow = match tool.name() {
                "time" => true,
                "memory" => bot.has_builtin(crate::store::BotTool::Memory),
                "web_search" => bot.has_builtin(crate::store::BotTool::Web),
                "read_file" | "send_image" => bot.has_builtin(crate::store::BotTool::Files),
                _ => false,
            };
            if allow {
                own.push(tool.clone());
            }
        }

        if bot.has_builtin(crate::store::BotTool::Web)
            && let Some((key, chrome)) = &turn.toolkit.firecrawl
        {
            own.extend(super::run::web_tools(key, *chrome));
        }

        scoped_tools.extend(turn.guarded(own, &[], &asker));

        if bot.has_builtin(crate::store::BotTool::Shell) {
            scoped_tools.extend(turn.run_command(asker));
        }

        turn.finish_tools(call, &mut scoped_tools);

        let stop = ctx.child_token();
        let running = Running::start(turn, call, &stop);
        let label = format!("{}: {task}", bot.name);
        lock(&turn.records).insert(
            call.to_owned(),
            Record {
                task: label,
                title: bot.name.clone(),
                model: choice.model.model.name().to_owned(),
                ms: None,
                status: Status::Running,
                summary: String::new(),
                steps: Vec::new(),
                dropped: 0,
            },
        );

        let held = match turn
            .app
            .subagents
            .hold(Pool::Chat, turn.user.id(), &stop)
            .await
        {
            Ok(held) => held,
            Err(Busy) => {
                drop(running);
                return Ok(ToolResult::failure(call, "Too many agents running."));
            }
        };

        let today = turn.user.today().await;
        let mut bot_context = format!(
            "Today is {today}.\nBot name: {}\n{}",
            bot.name,
            bot.memory_context()
        );
        if !bot.description.trim().is_empty() {
            bot_context.push_str("\nGoal: ");
            bot_context.push_str(bot.description.trim());
        }
        if !bot.instructions.trim().is_empty() {
            bot_context.push_str("\n\nBot instructions:\n");
            bot_context.push_str(bot.instructions.trim());
        }

        let (events, mut received) = mpsc::unbounded_channel();
        let spec = Spec {
            kind: &BOT_KIND,
            model: choice.model,
            routing: choice.routing,
            tools: scoped_tools,
            decisions: Vec::<Decision<()>>::new(),
            task: task.to_owned(),
            context: Some(bot_context),
            watch: Some(Watch {
                cancel: stop.clone(),
                events: Some(events),
            }),
            gate: None,
        };
        let running_fut = as_agent(
            AgentName::SubAgent,
            for_job(
                TurnKind::SubAgents.into(),
                turn.app.subagents.run_or_reply(turn.user.id(), spec),
            ),
        );
        tokio::pin!(running_fut);
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        let ended = loop {
            tokio::select! {
                ended = &mut running_fut => break ended,
                Some(event) = received.recv() => {
                    turn.follow(call, event);
                    ctx.progress("");
                }
                _ = heartbeat.tick() => ctx.progress(""),
            }
        };

        while let Ok(event) = received.try_recv() {
            turn.follow(call, event);
        }

        drop(held);
        drop(running);

        let turn_stopped = ctx.cancel_token().is_cancelled();
        let (status, result) = match ended {
            Ok(Ended::Replied(reply)) if reply.trim().is_empty() => (
                Status::Done,
                ToolResult::success(call, "The bot ended without a reply."),
            ),
            Ok(Ended::Replied(reply)) => (Status::Done, ToolResult::success(call, reply)),
            Ok(Ended::Decided(())) => (Status::Done, ToolResult::success(call, String::new())),
            Err(Failure::Cancelled) if !turn_stopped => {
                (Status::Stopped, ToolResult::success(call, STOPPED))
            }
            Err(Failure::Cancelled) => (Status::Stopped, ToolResult::failure(call, STOPPED)),
            Err(failure) => (
                Status::Failed,
                ToolResult::failure(call, format!("The bot {failure}.")),
            ),
        };
        let summary = result.output();
        turn.record(call, |record| {
            record.status = status;
            record.summary = summary;
        });

        Ok(result)
    }
}

/// An agent the user may stop, until it ends or its call is dropped with the turn: then it
/// can no longer be stopped, and a record still running is marked stopped.
struct Running<'a> {
    turn: &'a Turn,
    agent: String,
}

impl<'a> Running<'a> {
    fn start(turn: &'a Turn, agent: &str, stop: &CancellationToken) -> Self {
        let key = (turn.run.id.clone(), agent.to_owned());
        lock(&turn.app.agents.stops).insert(key, stop.clone());
        Self {
            turn,
            agent: agent.to_owned(),
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let key = (self.turn.run.id.clone(), self.agent.clone());
        lock(&self.turn.app.agents.stops).remove(&key);
        self.turn.record(&self.agent, |record| {
            if record.status == Status::Running {
                record.status = Status::Stopped;
                record.summary = STOPPED.to_owned();
            }
        });
    }
}

/// Takes `key` out of `map` when dropped, however the wait for it ends.
struct Removed<'a, V> {
    map: &'a Mutex<HashMap<String, V>>,
    key: String,
}

impl<V> Drop for Removed<'_, V> {
    fn drop(&mut self) {
        lock(self.map).remove(&self.key);
    }
}

/// Asks the user about an agent's call in its turn, and waits for the answer.
#[derive(Clone)]
struct AgentAsker {
    turn: Arc<Turn>,
    /// The `spawn_agent` call of the agent asking; `None` for the turn's own scripts.
    agent: Option<String>,
}

impl AgentAsker {
    /// How long the yes that covers `tool`'s later calls lasts, if there is one.
    fn allowed(&self, tool: &str) -> Option<AllowFor> {
        lock(&self.turn.allowed).get(tool).copied()
    }

    fn remember(&self, tool: &str, lasts: AllowFor) {
        if permissions::remembers(tool) {
            lock(&self.turn.allowed).insert(tool.to_owned(), lasts);
        }
    }

    /// Shows the card for `call_id` and waits for the answer, unless a message the user sent into
    /// the turn waits for it, which denies the call without asking.
    async fn wait(
        self,
        call_id: &str,
        approval: Approval,
        cancel: &CancellationToken,
    ) -> Option<Answered> {
        let turn = &self.turn;
        // A script's card goes under its `js` call, and one of the turn's own under itself: the
        // apps let a turn go on from an id of this form, and resume one from any other.
        let parent = self
            .agent
            .as_deref()
            .or_else(|| js::script_of(call_id))
            .unwrap_or(call_id);
        let query_id = agent_step_id(parent, call_id);
        let (answer, answered) = oneshot::channel();

        // Checked under the lock `steer_denying` sends under, so a message sent now either
        // finds this card to deny or is seen here.
        {
            let mut asks = lock(&turn.app.agents.asks);

            if turn.live.has_steers() {
                return Some(Answered::Steered);
            }

            asks.insert(
                query_id.clone(),
                Waiting {
                    user: turn.user.id().to_owned(),
                    run: turn.run.clone(),
                    answer,
                },
            );
        }

        let _waiting = Removed {
            map: &turn.app.agents.asks,
            key: query_id.clone(),
        };
        turn.app
            .park(
                &turn.user,
                &turn.run,
                &turn.live,
                Parked::new(query_id, approval),
            )
            .await;

        tokio::select! {
            answered = answered => answered.ok(),
            _ = cancel.cancelled() => None,
        }
    }
}

#[async_trait]
impl Asker for AgentAsker {
    async fn ask(
        &self,
        call_id: &str,
        tool: &str,
        approval: Approval,
        cancel: &CancellationToken,
    ) -> Asked {
        let turn = &self.turn;

        if let Some(lasts) = self.allowed(tool) {
            return Asked::Allowed(lasts);
        }

        // A yes on such a card counts for this call alone.
        let is_alone = lasting::is_card(&approval);
        let show = {
            let (asker, tool) = (self.clone(), tool.to_owned());
            // It may be allowed for the rest of the chat while it waits for another card.
            move || asker.allowed(&tool).is_none().then_some(approval)
        };
        let answered = {
            let (asker, tool) = (self.clone(), tool.to_owned());

            move |answer| {
                if let CardAnswer::Allowed {
                    decision,
                    for_session,
                } = answer
                    && !is_alone
                {
                    match AllowFor::of(decision, for_session) {
                        AllowFor::Once => {}
                        lasts => asker.remember(&tool, lasts),
                    }
                }
            }
        };

        let card = Card::new(show, answered);
        let (decision, for_session) = match self.answer(call_id, card, cancel).await {
            CardAnswer::Allowed {
                decision,
                for_session,
            } => (decision, for_session),
            CardAnswer::Covered => {
                return self.allowed(tool).map_or(Asked::Denied, Asked::Allowed);
            }
            CardAnswer::Skipped => return Asked::Skipped,
            CardAnswer::Denied => return Asked::Denied,
        };
        let user = &turn.user;

        match decision {
            ApprovalDecision::Deny {} => Asked::Denied,
            _ if is_alone => Asked::Allowed(AllowFor::Once),
            ApprovalDecision::Always {} => {
                if let Err(error) = permissions::allow_always_in(user, tool, false).await {
                    log::warn!(
                        "permissions: unable to save; run_id={} error={error:#}",
                        turn.run.id
                    );
                }

                Asked::Allowed(AllowFor::Always)
            }
            ApprovalDecision::Allow {} if for_session => {
                if let Err(error) = permissions::allow_in_chat(user, turn.chat, tool, false).await {
                    log::warn!(
                        "permissions: unable to allow for the chat; run_id={} error={error:#}",
                        turn.run.id
                    );
                }

                Asked::Allowed(AllowFor::Chat)
            }
            ApprovalDecision::Allow {} => Asked::Allowed(AllowFor::Once),
        }
    }

    async fn answer(&self, call_id: &str, card: Card, cancel: &CancellationToken) -> CardAnswer {
        let (asker, call_id, stop) = (self.clone(), call_id.to_owned(), cancel.clone());
        let answer = self.turn.cards.run(move |()| {
            card.ask(async move |approval| asker.card_answer(&call_id, approval, &stop).await)
                .boxed()
        });

        tokio::select! {
            biased;
            answer = answer => answer,
            _ = cancel.cancelled() => CardAnswer::Denied,
        }
    }
}

impl AgentAsker {
    async fn card_answer(
        self,
        call_id: &str,
        approval: Approval,
        cancel: &CancellationToken,
    ) -> CardAnswer {
        match self.wait(call_id, approval, cancel).await {
            Some(Answered::Decided {
                decision: ApprovalDecision::Deny {},
                ..
            })
            | None => CardAnswer::Denied,
            Some(Answered::Decided {
                decision,
                for_session,
            }) => CardAnswer::Allowed {
                decision,
                for_session,
            },
            Some(Answered::Steered) => CardAnswer::Skipped,
        }
    }
}

#[cfg(test)]
#[path = "../tests/app_agents.rs"]
mod tests;
