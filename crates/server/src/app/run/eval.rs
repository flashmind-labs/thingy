//! Runs one prompt on several models in a user's chat, as a turn would, without acting:
//! `thingy-server admin eval-models`. Reads run for real. A call that acts, or one of a tool it
//! does not know, is not done: the model is told the user denied it and the report keeps
//! what it would have sent. Nothing is saved to the chat, its memory or skills, and no
//! watcher reads the runs.

use super::{
    super::{App, context::ContextInput, learning::drop_follow_ups, memory_context},
    IDLE_TIMEOUT, TOOL_IDLE_TIMEOUT, failure_message, prompt,
    steer::{self, Pass},
    turn::{recall_for, saved_memories, shared_from, with_shared_line},
};
use crate::{
    account::user::User,
    agent::{
        compaction, gates,
        live::LiveRun,
        metering::{ForJob, current_work},
        shared_chat::user_wrote,
    },
    app::{
        Draws, Message,
        admin::{CallOutcome, EvalEvent, EvalModels, RunTotals},
    },
    apps::{
        bound, markdown,
        permissions::{self, Approved, Rules, ServerHints, ToolSlug},
        shelf::{self, Group, Shelf},
    },
    protocol::{AppIntegration, DeviceKind, Run},
    store::{StoredBody, StoredMessage},
    tools::{self, ask_user::AskUserTool, chat, mcp_servers},
};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use flashmind::{
    core::{Agent, CancellationToken, Conversation, ConversationEntry},
    types::{
        AgentEvent, AgentInput, Model, ReasoningLevel, ToolNamespace, ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use futures::{StreamExt, future::join_all};
use rust_decimal::Decimal;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    mem,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc::UnboundedSender, time::timeout_at};
use uuid::Uuid;

/// What the desktop app draws under a reply; the eval runs as a desktop turn.
const DRAWS: Draws = Draws {
    openui: true,
    sources: true,
    secrets: false,
    choices: true,
    browser: false,
    trips: true,
};

/// The longest a call's arguments run in the report's list of calls.
const SHORT_ARGS: usize = 160;

/// Where the history the models start from ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum History {
    /// All of the chat's history.
    Chat,
    /// None.
    Fresh,
    /// The chat's history before its first user message holding this text.
    Before(String),
}

/// Where the runs' events go as they happen.
pub(crate) type Events = UnboundedSender<EvalEvent>;

/// What of the user's data the runs see: the chat the chat tools take as this one, and the
/// time before which messages and memories were there, for a history cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) chat: Uuid,
    pub(crate) before: Option<DateTime<Utc>>,
}

/// One model's run.
#[derive(Debug, Default)]
pub(crate) struct ModelRun {
    pub(crate) model: String,
    pub(crate) calls: Vec<Call>,
    pub(crate) reply: String,
    pub(crate) usage: Totals,
    pub(crate) elapsed: Duration,
    pub(crate) end: End,
}

/// A tool call a model made.
#[derive(Debug, Clone)]
pub(crate) struct Call {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) args: Value,
    pub(crate) outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Still running when the run ended.
    Open,
    Ran {
        success: bool,
    },
    /// It acts, so it was not done.
    Blocked,
}

/// How a run ended.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum End {
    #[default]
    Replied,
    /// It made more tool calls than the eval allows.
    StepLimit,
    TimedOut,
    Failed(String),
}

/// What a run's model requests used.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Totals {
    pub(crate) requests: u32,
    pub(crate) prompt: u64,
    pub(crate) completion: u64,
    pub(crate) cache_read: u64,
    /// USD the provider billed, when it said.
    pub(crate) cost: Option<Decimal>,
}

/// The calls [`Dry`] refused, by call id, with the arguments they had.
pub(crate) type Refused = HashMap<String, Value>;

/// Lets a tool's call run only when it reads; one that acts is answered as denied and kept.
pub(crate) struct Dry {
    tool: Arc<dyn Tool>,
    judge: Arc<Judge>,
    blocked: Arc<Mutex<Refused>>,
}

/// Says whether a call acts, from what the permissions code knows of app tools and what
/// the eval knows of the server's own.
#[derive(Default)]
pub(crate) struct Judge {
    pub(crate) hinted: HashSet<ToolSlug>,
    pub(crate) said: ServerHints,
}

impl Judge {
    /// Whether a call of `tool` with `args` acts. A tool neither the eval nor the
    /// permissions code knows acts.
    pub(crate) fn acts(&self, tool: &str, args: &Value) -> bool {
        if let Some(reads) = server_tool_reads(tool, args) {
            return !reads;
        }

        permissions::app_call_acts(tool, args, &self.hinted, &self.said).unwrap_or(true)
    }
}

/// The server's own tools that only read, or `None` for one the eval does not take as a read.
/// Tools that save, send, schedule, install, connect, run commands or wait for the user are
/// not here, so they count as acting.
fn server_tool_reads(tool: &str, args: &Value) -> Option<bool> {
    const READS: &[&str] = &[
        "get_time",
        tools::documents::SEARCH,
        tools::documents::READ,
        "chat_search",
        "chat_read",
        "get_location",
        "place_list",
        "cron_list",
        "event_topics",
        "event_recent",
        "web_search",
        "x_search",
        "web_search_read",
        "web_scrape",
        "web_map",
        "web_crawl",
        "web_extract",
        "web_batch_scrape",
        "decision",
        "get_route",
        tools::SHOW_ROUTE,
        "read_file",
        "mcp_list",
        shelf::NAME,
        "task_progress",
        tools::STOCK_QUOTE,
    ];
    let action = || args.get("action").and_then(Value::as_str);

    match tool {
        _ if READS.contains(&tool) => Some(true),
        tools::memory::NAME => Some(matches!(action(), Some("recall" | "history"))),
        tools::skills::NAME => Some(action() == Some("view")),
        "habit" => Some(action() == Some("status")),
        _ => None,
    }
}

/// Wraps every tool of `registry` in [`Dry`], noting refused calls in `blocked`.
pub(crate) fn dry_run(
    registry: &mut ToolRegistry,
    judge: Arc<Judge>,
    blocked: Arc<Mutex<Refused>>,
) {
    let all: Vec<Arc<dyn Tool>> = registry
        .list()
        .into_iter()
        .filter_map(|name| registry.get(name).cloned())
        .collect();

    for tool in all {
        registry.register(Arc::new(Dry {
            tool,
            judge: judge.clone(),
            blocked: blocked.clone(),
        }));
    }
}

#[async_trait]
impl Tool for Dry {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        if self.judge.acts(self.tool.name(), &ctx.args) {
            crate::lock(&self.blocked).insert(ctx.tool_call_id.to_owned(), ctx.args.clone());
            return Ok(ToolResult::success(ctx.tool_call_id, permissions::DENIED));
        }

        self.tool.execute(ctx).await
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

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }
}

/// The user's app tools and rules, loaded once for every model.
struct Apps {
    /// The apps the turn context names.
    connected: Vec<AppIntegration>,
    /// Added servers whose tools load on demand.
    groups: Vec<Group>,
    tools: Vec<Arc<dyn Tool>>,
    rules: Rules,
    judge: Arc<Judge>,
}

impl App {
    /// Runs `request` on each of its models, at once or one after another, sending what
    /// they do to `events`, and returns the report.
    pub(crate) async fn eval_models(
        self: &Arc<Self>,
        request: &EvalModels,
        events: &Events,
    ) -> Result<String> {
        let Some(user) = self
            .users()
            .into_iter()
            .find(|user| user.id() == request.user)
        else {
            bail!("no such user");
        };
        let chat: Uuid = request.chat.parse().context("chat is not a UUID")?;
        let models: Vec<Model> = request
            .models
            .iter()
            .map(|model| model.parse().with_context(|| format!("model {model}")))
            .collect::<Result<_>>()?;
        let history = request.history();
        let (mut conversation, seen) = self.eval_history(&user, chat, &history).await?;
        drop_follow_ups(&mut conversation);

        let (composio, mcp, connected) =
            tokio::join!(user.app_tools(), user.mcp_tools(), user.apps());
        let mut rules = user.app_rules().await.unwrap_or_default();

        if let Ok(allows) = user.chat_allows(chat).await {
            rules.allow_in_chat(allows);
        }

        let mut said = mcp.said;
        said.extend(composio.said);
        let apps = Apps {
            connected: connected.unwrap_or_default(),
            groups: composio.groups.into_iter().chain(mcp.groups).collect(),
            tools: composio.tools.into_iter().chain(mcp.tools).collect(),
            rules,
            judge: Arc::new(Judge {
                hinted: composio.hinted,
                said,
            }),
        };
        let thinking = request.thinking.unwrap_or(self.llm.reasoning);
        let _ = events.send(EvalEvent::Started {
            prompt: request.prompt.clone(),
            chat: request.chat.clone(),
            history: history_label(&history),
            thinking: Some(thinking),
            models: models.iter().map(Model::to_string).collect(),
        });
        let started = Instant::now();
        let (user, conversation, apps) = (&user, &conversation, &apps);
        let one = |model: Model| async move {
            let run = self.eval_one(user, conversation, apps, &model, request, seen, events);
            let run = run.await;
            let _ = events.send(done(&run));
            run
        };
        let runs = match request.sequential {
            true => {
                let mut runs = Vec::new();

                for model in models {
                    runs.push(one(model).await);
                }

                runs
            }
            false => join_all(models.into_iter().map(one)).await,
        };
        log::info!(
            "eval: {} models in {} s; user={user}",
            runs.len(),
            started.elapsed().as_secs()
        );

        Ok(report(request, &history, thinking, &runs))
    }

    /// The chat's history the runs start from, never saved back, and what they may see.
    /// A fresh start reads no chat as this one; a cut one sees nothing from the cut on.
    async fn eval_history(
        &self,
        user: &User,
        chat: Uuid,
        history: &History,
    ) -> Result<(Conversation, Seen)> {
        let mut conversation = user
            .context(chat)
            .await?
            .map_or_else(Conversation::new, |context| context.conversation);

        match history {
            History::Chat => Ok((conversation, Seen { chat, before: None })),
            History::Fresh => Ok((
                Conversation::new(),
                Seen {
                    chat: Uuid::new_v4(),
                    before: None,
                },
            )),
            History::Before(text) => {
                cut_before(&mut conversation, text)?;
                let messages = user.session_messages(chat).await?.unwrap_or_default();
                let Some(before) = cut_time(&messages, text) else {
                    bail!("no saved user message in the chat holds that text");
                };
                Ok((
                    conversation,
                    Seen {
                        chat,
                        before: Some(before),
                    },
                ))
            }
        }
    }

    /// One model's run on its own copy of the history.
    #[allow(clippy::too_many_arguments)]
    async fn eval_one(
        self: &Arc<Self>,
        user: &Arc<User>,
        history: &Conversation,
        apps: &Apps,
        model: &Model,
        request: &EvalModels,
        seen: Seen,
        events: &Events,
    ) -> ModelRun {
        let started = Instant::now();
        let mut run = ModelRun {
            model: model.to_string(),
            ..ModelRun::default()
        };

        if let Err(error) = self
            .eval_turn(
                user,
                history.clone(),
                apps,
                model,
                request,
                seen,
                events,
                &mut run,
            )
            .await
        {
            run.end = End::Failed(format!("{error:#}"));
        }

        run.elapsed = started.elapsed();
        run
    }

    #[allow(clippy::too_many_arguments)]
    async fn eval_turn(
        self: &Arc<Self>,
        user: &Arc<User>,
        mut conversation: Conversation,
        apps: &Apps,
        model: &Model,
        request: &EvalModels,
        seen: Seen,
        events: &Events,
        out: &mut ModelRun,
    ) -> Result<()> {
        let chat: Uuid = request.chat.parse().context("chat is not a UUID")?;
        let blocked = Arc::new(Mutex::new(Refused::new()));
        let (registry, shelf) = self
            .eval_tools(user, chat, seen, &conversation, apps, blocked.clone())
            .await;
        let prompt = prompt::system_prompt(&prompt::Offer {
            tool: &|name| registry.contains(name),
            mac: None,
            server: user.runs_on_server(),
            secrets: false,
            bot: None,
        });
        let from = shared_from(user, chat).await?;
        conversation.set_system(with_shared_line(from.as_deref(), prompt));
        let can_map = gates::MAP_TOOLS.iter().any(|tool| registry.contains(tool));
        let can_schedule = gates::SCHEDULE_TOOLS
            .iter()
            .any(|tool| registry.contains(tool));

        let message = eval_message(chat, &request.prompt);
        let mut turn_context = self
            .build_context(
                user,
                &conversation,
                ContextInput {
                    message: &message,
                    apps: &apps.connected,
                    shelf: &shelf,
                    mac: false,
                    desktop: false,
                    bot: None,
                    // The profile now may hold what was learned after the cut; the history keeps
                    // the one it had then.
                    include_profile: seen.before.is_none(),
                    sees: crate::routines::cron::Sees::Chat,
                },
            )
            .await;
        let mut recalled = saved_memories(user, &mut conversation, seen.before).await;
        let _ = recall_for(
            user,
            &conversation,
            &request.prompt,
            chat,
            seen.before,
            &mut recalled,
        )
        .await;

        let thinking = request.thinking.unwrap_or(self.llm.reasoning);
        let mut llm = self
            .llm
            .with_model(model.clone())
            .with_user(user.id())
            .with_reasoning(thinking)
            .with_session_id(chat);
        if let Some(routing) = self.models.routing(model) {
            llm.provider_preferences = Some(routing.clone());
        }

        let settings = self
            .store
            .compaction_settings(user.id())
            .await
            .unwrap_or(compaction::DEFAULTS);
        let window = self.provider.context_window(model).await;
        let provider = Arc::new(ForJob::new(
            self.provider.clone(),
            current_work(),
            user.id(),
        ));
        let mut agent = Agent::builder(provider)
            .llm(llm)
            .tools(registry)
            .allow_parallel_tool_calls(true)
            .compaction_override(Some(compaction::agent_rule(window, &settings)))
            .build()
            .await;

        let mut input = AgentInput::User {
            content: request.prompt.clone(),
            context: None,
            parts: None,
        };
        let mut checks_left = 1;
        let mut checked_to = 0;

        loop {
            // Flashmind removes memory entries after each agent pass.
            memory_context::strip_all(&mut conversation);
            memory_context::restore(&mut conversation, &recalled, false);
            if let Some(turn_context) = turn_context.take() {
                conversation.add(turn_context.into_entry());
            }
            let cancel = CancellationToken::new();
            // Nobody watches or steers the run; it only carries the cancel.
            let live = LiveRun::new(cancel.clone());
            let ended = {
                let stream = steer::run(
                    &mut agent,
                    &mut conversation,
                    cancel.clone(),
                    mem::take(&mut input),
                    &live,
                    chrono::Utc::now(),
                    None,
                );
                tokio::pin!(stream);
                let limits = Limits {
                    max_calls: request.max_calls,
                };
                follow(stream, &cancel, limits, &blocked, events, out).await
            };

            if ended != End::Replied {
                out.end = ended;
                return Ok(());
            }

            if checks_left == 0 {
                return Ok(());
            }
            checks_left -= 1;
            let Some(decision) = user.decision() else {
                return Ok(());
            };
            let calls: Vec<gates::Call> = out
                .calls
                .iter()
                .filter_map(|call| match call.outcome {
                    Outcome::Ran { success } => Some(gates::Call {
                        name: call.name.clone(),
                        success,
                    }),
                    Outcome::Open | Outcome::Blocked => None,
                })
                .collect();
            let scheduled = self.scheduled_tasks(user, None).await;
            let draft = gates::Draft {
                asked: &request.prompt,
                reply: &out.reply[checked_to..],
                calls: &calls,
                scheduled: &scheduled,
                can_map,
                can_schedule,
            };
            let verdict = gates::review(&decision, &draft).await;
            checked_to = out.reply.len();
            let Some(verdict) = verdict else {
                return Ok(());
            };

            if verdict.unfinished() {
                checks_left = 1;
            }

            conversation.add(ConversationEntry::system_message(verdict.note));
        }
    }

    /// The tools a desktop turn in `chat` gets, without the Mac, command sessions or
    /// agents, each wrapped in [`Dry`]. Chats and memories read as `seen` allows.
    async fn eval_tools(
        self: &Arc<Self>,
        user: &Arc<User>,
        chat: Uuid,
        seen: Seen,
        conversation: &Conversation,
        apps: &Apps,
        blocked: Arc<Mutex<Refused>>,
    ) -> (ToolRegistry, Shelf) {
        let run = Run {
            id: format!("eval-{}", Uuid::new_v4()),
            session_id: chat.to_string(),
            status: "running".to_owned(),
            scheduled: None,
        };
        let timezone = user.get_timezone().await.ok();
        let web = self.web_access(user).await;
        let mut registry = tools::registry(
            self.clone(),
            &run,
            user,
            tools::Caller {
                bot_id: None,
                recalled: tools::memory::Recalled::default(),
                timezone: timezone.as_deref(),
                origin: DeviceKind::Desktop {},
                draws: DRAWS,
                transitous: self.tools.transitous.clone(),
            },
        );
        let _ = user.memory_provider().await;
        tools::memory::register(&mut registry, user, &run.session_id, seen.before, None);
        registry.register(Arc::new(chat::ChatSearchTool {
            user: user.clone(),
            chat: seen.chat,
            before: seen.before,
        }));
        registry.register(Arc::new(chat::ChatReadTool {
            user: user.clone(),
            chat: seen.chat,
            before: seen.before,
        }));
        self.register_server_tools(&mut registry, user, chat, &web, false);
        registry.register(Arc::new(tools::SendImageTool));
        registry.register(Arc::new(tools::ConnectAppTool {
            user: user.clone(),
            desktop: None,
        }));
        registry.register(Arc::new(tools::InstallSkillTool {
            store: self.store.clone(),
            owner: user.skill_owner(),
            approved: Approved::default(),
            folders: None,
        }));
        registry.register(Arc::new(mcp_servers::ListMcpServersTool {
            user: user.clone(),
        }));
        registry.register(Arc::new(mcp_servers::AddMcpServerTool {
            user: user.clone(),
            desktop: None,
            approved: Approved::default(),
            untrusted: false,
        }));
        registry.register(Arc::new(mcp_servers::SetMcpProxyTool {
            user: user.clone(),
            approved: Approved::default(),
            untrusted: false,
        }));
        registry.register(Arc::new(mcp_servers::SetMcpComputerTool {
            user: user.clone(),
            approved: Approved::default(),
            untrusted: false,
        }));
        registry.register(Arc::new(mcp_servers::RestartMcpServerTool {
            user: user.clone(),
            untrusted: false,
        }));
        registry.register(Arc::new(mcp_servers::SetMcpServerIconTool {
            user: user.clone(),
            untrusted: false,
        }));
        registry.register(Arc::new(mcp_servers::RemoveMcpServerTool {
            user: user.clone(),
            approved: Approved::default(),
            untrusted: false,
        }));
        registry.register(Arc::new(AskUserTool {
            app: self.clone(),
            user: user.id().to_owned(),
            run_id: run.id.clone(),
            session_id: run.session_id.clone(),
            cards: DRAWS.choices,
        }));

        let server = match user.runs_on_server() {
            true => tools::ServerAccess::Runs,
            false if user.is_member() => tools::ServerAccess::Closed,
            false => tools::ServerAccess::Off,
        };
        let devices = Arc::new(tools::Devices {
            server,
            workspace: tools::server_shell::WORKSPACE.into(),
            mac_name: None,
            mac: tools::MacAccess::NotConnected,
        });

        if server == tools::ServerAccess::Runs {
            registry.register(Arc::new(tools::RunCommandTool::new(
                devices.clone(),
                Approved::default(),
                None,
            )));
        }

        registry.register(Arc::new(tools::ReadFileTool::new(
            user.clone(),
            chat,
            devices.clone(),
            None,
        )));
        registry.register(Arc::new(tools::SendFileTool::new(
            user.clone(),
            chat,
            devices,
            Approved::default(),
            false,
        )));

        // A turn keeps files from app results in the chat; the eval saves nothing.
        let app_tools = bound::wrap(markdown::wrap(apps.tools.clone()));

        if registry.contains("cron_create") {
            registry.register(Arc::new(crate::apps::grants::RequestGrantTool {
                user: user.clone(),
                approved: Approved::default(),
            }));
        }

        for tool in permissions::guard(
            app_tools,
            apps.rules.clone(),
            Approved::default(),
            &apps.judge.hinted,
            &apps.judge.said,
            None,
            None,
        ) {
            registry.register(tool);
        }

        dry_run(&mut registry, apps.judge.clone(), blocked);
        // Apps, added servers and the built-in groups are deferred, as in a turn.
        let groups = apps
            .groups
            .iter()
            .cloned()
            .chain(shelf::built_in_groups())
            .collect();
        let shelf = Shelf::take(&mut registry, groups, conversation);
        // Last, so that scripts call the dry tools.
        tools::js::register(&mut registry, Arc::new(()), None);

        (registry, shelf)
    }
}

/// When a run stops: after `max_calls` tool calls in all when set.
struct Limits {
    max_calls: Option<usize>,
}

/// Follows one agent pass into `out` and `events`, stopping it at its `limits` or when
/// nothing comes for an idle limit.
async fn follow(
    mut stream: impl futures::Stream<Item = Pass> + Unpin,
    cancel: &CancellationToken,
    limits: Limits,
    blocked: &Mutex<Refused>,
    events: &Events,
    out: &mut ModelRun,
) -> End {
    let Limits { max_calls } = limits;
    let mut tools_running = 0usize;
    let mut after_tool = false;

    loop {
        let idle = if tools_running > 0 {
            TOOL_IDLE_TIMEOUT
        } else {
            IDLE_TIMEOUT
        };
        let until = tokio::time::Instant::now() + idle;
        let event = match timeout_at(until, stream.next()).await {
            Ok(Some(Pass::Agent(event))) => event,
            Ok(Some(
                Pass::Steered(_)
                | Pass::AgentsFinished
                | Pass::Heartbeat
                | Pass::Compacting
                | Pass::Checkpoint(_),
            )) => continue,
            Ok(None) => return End::Failed("the run stopped without a reply".to_owned()),
            Err(_) => {
                cancel.cancel();
                return End::TimedOut;
            }
        };

        match event {
            AgentEvent::ReasoningDelta(delta) => {
                let _ = events.send(EvalEvent::Thinking {
                    model: out.model.clone(),
                    delta,
                });
            }
            AgentEvent::TextDelta(delta) => {
                // Text after a tool call starts a new paragraph.
                let delta = match mem::take(&mut after_tool) && !out.reply.trim_end().is_empty() {
                    true => format!("\n\n{delta}"),
                    false => delta,
                };
                out.reply.push_str(&delta);
                let _ = events.send(EvalEvent::Reply {
                    model: out.model.clone(),
                    delta,
                });
            }
            AgentEvent::ToolStart {
                name,
                id,
                arguments,
                ..
            } => {
                tools_running += 1;
                after_tool = true;
                let _ = events.send(EvalEvent::Call {
                    model: out.model.clone(),
                    id: id.clone(),
                    name: name.clone(),
                    args: arguments.clone(),
                });
                out.calls.push(Call {
                    id,
                    name,
                    args: arguments,
                    outcome: Outcome::Open,
                });

                if max_calls.is_some_and(|max| out.calls.len() > max) {
                    cancel.cancel();
                    return End::StepLimit;
                }
            }
            AgentEvent::ToolResult { id, success, .. } => {
                tools_running = tools_running.saturating_sub(1);
                let refused = crate::lock(blocked).get(&id).cloned();

                if let Some(call) = out.calls.iter_mut().rev().find(|call| call.id == id) {
                    match refused {
                        Some(args) => {
                            call.outcome = Outcome::Blocked;
                            call.args = args;
                        }
                        None => call.outcome = Outcome::Ran { success },
                    }

                    let _ = events.send(result(&out.model, call));
                }
            }
            AgentEvent::Usage(usage) => {
                out.usage.requests += 1;
                out.usage.prompt += u64::from(usage.prompt_tokens);
                out.usage.completion += u64::from(usage.completion_tokens);
                out.usage.cache_read += u64::from(usage.cache_read_tokens);

                if let Some(billed) = usage.billed_usd {
                    out.usage.cost = Some(out.usage.cost.unwrap_or_default() + billed);
                }
            }
            AgentEvent::Interrupted { tool_call_id, .. } => {
                // A tool that asks the user stops here; the eval answers it as denied.
                tools_running = tools_running.saturating_sub(1);

                if let Some(call) = out.calls.iter_mut().find(|call| call.id == tool_call_id) {
                    call.outcome = Outcome::Blocked;
                    let _ = events.send(result(&out.model, call));
                }
            }
            AgentEvent::Done(_) => return End::Replied,
            AgentEvent::Cancelled => return End::Failed("cancelled".to_owned()),
            AgentEvent::Error(error) => {
                return End::Failed(format!(
                    "{} ({})",
                    failure_message(&error),
                    first_line(&error)
                ));
            }
            _ => {}
        }
    }
}

/// Cuts `conversation` before its first user message holding `text`, with the turn
/// context and memories saved just before it.
pub(crate) fn cut_before(conversation: &mut Conversation, text: &str) -> Result<()> {
    let entries = conversation.entries();
    let Some(at) = entries
        .iter()
        .position(|entry| user_wrote(entry) && entry.content().contains(text))
    else {
        bail!("no user message in the chat's history holds that text");
    };
    // The turn's context and the memories recalled for it sit just before it.
    let at = entries[..at]
        .iter()
        .rposition(|entry| !(entry.is_system_message() || memory_context::is_memory(entry)))
        .map_or(0, |before| before + 1);
    conversation.truncate(at);
    Ok(())
}

/// When the first saved user message holding `text` was sent: where a cut history ends.
pub(crate) fn cut_time(messages: &[StoredMessage], text: &str) -> Option<DateTime<Utc>> {
    messages
        .iter()
        .find(|message| match &message.body {
            StoredBody::User { content, .. } => !message.copied && content.contains(text),
            _ => false,
        })
        .map(|message| message.sent_at)
}

/// The event for how `call` ended.
fn result(model: &str, call: &Call) -> EvalEvent {
    let outcome = match call.outcome {
        Outcome::Ran { success: true } | Outcome::Open => CallOutcome::Ran,
        Outcome::Ran { success: false } => CallOutcome::Failed,
        Outcome::Blocked => CallOutcome::Blocked,
    };
    EvalEvent::Result {
        model: model.to_owned(),
        id: call.id.clone(),
        outcome,
        args: call.args.clone(),
    }
}

/// The event for a finished run.
fn done(run: &ModelRun) -> EvalEvent {
    EvalEvent::Done {
        model: run.model.clone(),
        totals: RunTotals {
            end: end_label(&run.end).to_owned(),
            error: match &run.end {
                End::Failed(error) => Some(error.clone()),
                _ => None,
            },
            requests: run.usage.requests,
            tokens_in: run.usage.prompt,
            tokens_out: run.usage.completion,
            cached: run.usage.cache_read,
            cost: run.usage.cost,
            seconds: run.elapsed.as_secs_f64(),
        },
    }
}

/// Where the history starts, in words.
fn history_label(history: &History) -> String {
    match history {
        History::Chat => "the chat's history".to_owned(),
        History::Fresh => "no history".to_owned(),
        History::Before(text) => format!("the history before \"{text}\""),
    }
}

/// The message the turn context is built for: a typed desktop prompt.
fn eval_message(chat: Uuid, prompt: &str) -> Message {
    Message {
        mentions: Vec::new(),
        session_id: chat,
        request_id: Uuid::new_v4(),
        message: prompt.to_owned(),
        bot_id: None,
        cron_id: None,
        scheduled: None,
        always_sent: false,
        woken: None,
        images: Vec::new(),
        files: Vec::new(),
        voice: None,
        spoken: false,
        answer: None,
        model: None,
        thinking: None,
        origin: DeviceKind::Desktop {},
        platform: None,
        draws: DRAWS,
        handed: None,
        sight: None,
        screen: None,
        resumed: false,
        untrusted: false,
        read_shared: false,
    }
}

fn first_line(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(200) {
        Some((at, _)) => &line[..at],
        None => line,
    }
}

/// `text` cut to `max` characters.
fn short(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text.to_owned(),
    }
}

/// The Markdown report: a table of all runs, then each run's calls and reply.
pub(crate) fn report(
    request: &EvalModels,
    history: &History,
    thinking: ReasoningLevel,
    runs: &[ModelRun],
) -> String {
    let mut out = String::new();
    let start = history_label(history);
    let _ = writeln!(out, "# Model eval\n");
    let _ = writeln!(out, "- Prompt: {}", request.prompt);
    let _ = writeln!(out, "- Chat: {}, from {start}", request.chat);
    let _ = writeln!(out, "- Thinking: {thinking}");
    match request.max_calls {
        Some(max) => {
            let _ = writeln!(
                out,
                "- At most {max} tool calls per run. Calls that act were not done.\n"
            );
        }
        None => {
            let _ = writeln!(
                out,
                "- No limit on tool calls. Calls that act were not done.\n"
            );
        }
    }
    let _ = writeln!(
        out,
        "| Model | End | Calls | Not done | Tokens in / out | Cost | Time |"
    );
    let _ = writeln!(out, "|---|---|---|---|---|---|---|");

    for run in runs {
        let blocked = run
            .calls
            .iter()
            .filter(|call| call.outcome == Outcome::Blocked)
            .count();
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} / {} | {} | {:.1} s |",
            run.model,
            end_label(&run.end),
            run.calls.len(),
            blocked,
            run.usage.prompt,
            run.usage.completion,
            cost_label(run.usage.cost),
            run.elapsed.as_secs_f64(),
        );
    }

    for run in runs {
        let _ = writeln!(out, "\n## {}\n", run.model);
        let _ = writeln!(
            out,
            "{}, {} requests, {} tokens in ({} cached), {} out, {}, {:.1} s\n",
            end_label(&run.end),
            run.usage.requests,
            run.usage.prompt,
            run.usage.cache_read,
            run.usage.completion,
            cost_label(run.usage.cost),
            run.elapsed.as_secs_f64(),
        );

        if let End::Failed(error) = &run.end {
            let _ = writeln!(out, "Error: {error}\n");
        }

        let _ = writeln!(out, "### Calls\n");

        if run.calls.is_empty() {
            let _ = writeln!(out, "None.");
        }

        for (n, call) in run.calls.iter().enumerate() {
            let outcome = match call.outcome {
                Outcome::Open => "unfinished",
                Outcome::Ran { success: true } => "ran",
                Outcome::Ran { success: false } => "failed",
                Outcome::Blocked => "NOT DONE",
            };
            let _ = writeln!(
                out,
                "{}. `{}` {} ({outcome})",
                n + 1,
                call.name,
                short(&call.args.to_string(), SHORT_ARGS).replace('`', "'"),
            );
        }

        let attempts: Vec<&Call> = run
            .calls
            .iter()
            .filter(|call| call.outcome == Outcome::Blocked)
            .collect();

        if !attempts.is_empty() {
            let _ = writeln!(out, "\n### Would have sent\n");

            for call in attempts {
                let args = serde_json::to_string_pretty(&call.args).unwrap_or_default();
                let _ = writeln!(out, "`{}`\n\n```json\n{args}\n```\n", call.name);
            }
        }

        let _ = writeln!(out, "\n### Reply\n");
        let reply = run.reply.trim();
        let _ = writeln!(out, "{}", if reply.is_empty() { "(none)" } else { reply });
    }

    out
}

fn end_label(end: &End) -> &'static str {
    match end {
        End::Replied => "replied",
        End::StepLimit => "step limit",
        End::TimedOut => "timed out",
        End::Failed(_) => "failed",
    }
}

fn cost_label(cost: Option<Decimal>) -> String {
    match cost {
        Some(cost) => format!("${:.4}", cost),
        None => "n/a".to_owned(),
    }
}
