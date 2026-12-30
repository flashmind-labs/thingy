//! `js`: scripts in flashmind's Boa sandbox that call the agent's other tools, so several calls
//! and the filtering of their results take one model turn.
//!
//! The sandbox reaches no files, network, processes or timers by itself: what a script does goes
//! through the tools of the agent that runs it, under the same rules. A call that asks the user
//! shows its card, and the script waits for the answer.

use crate::{
    account::user::User,
    agent::shared_chat,
    apps::{
        permissions::{self, Allowed, ApprovalPayload, Approved, Asked, Asker},
        shelf,
    },
    protocol::Approval,
    tools::{command_secrets::AllowFor, lasting, mac, media},
};
use async_trait::async_trait;
use flashmind::{
    core::CancellationToken,
    tools::JsTool,
    types::{
        ToolCall, ToolRegistry,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use futures::{StreamExt, stream::FuturesUnordered};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{RwLock, mpsc, oneshot};

pub(crate) const NAME: &str = "js";

/// What joins a `js` call's id and the number of a call its script made, as flashmind does.
const SCRIPT_CALL: &str = ":js:";

/// How often a running script tells the turn it still works, so a long call or a card waiting
/// for the user does not count as a stalled turn.
const HEARTBEAT: Duration = Duration::from_secs(30);

/// What a script reads for a call that asks the user where no card can wait.
const NEEDS_USER: &str = "Not done: this call asks the user first, and a script cannot wait for \
     their answer here. Make the call directly, outside js.";

const BUSY: &str = "Not done: another script runs. Run this one when it is done.";

/// What a script reads for a paid 3D call. Stopping the turn drops a script half way, but such a
/// call must settle with Meshy first, or what was paid for is lost.
const PAID: &str =
    "Not done: a paid 3D call does not run in a script. Make it directly, outside js.";

const DESCRIPTION: &str = "Run a JavaScript async function body in a sandbox (top-level await and \
     return work) that can call your other tools, so several calls and the filtering of their \
     results take one step. Use it when it saves steps or keeps a large result out of your \
     context: calls that need each other's results, the same call over many items, or a few \
     facts out of long output; also for maths, dates and reshaping data. Make a single call with \
     a short result directly.\n\
     - `await tools.<name>({...})` takes the tool's own arguments and returns `{ ok, output }`. \
     `output` is text: use `JSON.parse` when the tool returns JSON. Check `ok`: a failed or \
     denied call does not throw. Run independent calls with `Promise.all`.\n\
     - A call that asks the user shows its card and the script waits for the answer. Do not retry \
     a denied call. Make paid 3D calls directly.\n\
     - `return value`, `text(...values)` or `console.log(...)` send output back to you: only what \
     you need, not whole results. Pictures a tool returns are left out.\n\
     - `store(key, value)` / `load(key)` keep JSON values across `js` calls in this turn. \
     `listTools()` lists what you can call; find an app's tools with `tool_search` first, to know their arguments.\n\
     - No files, network, processes, timers or imports except through `tools`.";

/// The `js` call whose script made call `call_id`.
pub(crate) fn script_of(call_id: &str) -> Option<&str> {
    call_id.rsplit_once(SCRIPT_CALL).map(|(script, _)| script)
}

/// The tools an agent's scripts call: the ones the agent has, as it has them.
#[derive(Clone, Default)]
struct ScriptTools(Arc<Mutex<ToolRegistry>>);

impl ScriptTools {
    fn add(&self, tool: Arc<dyn Tool>) {
        crate::lock(&self.0).register(tool);
    }

    fn now(&self) -> ToolRegistry {
        crate::lock(&self.0).clone()
    }
}

/// Hears of each call a script makes, to show it and to count it as the turn's.
pub(crate) trait Follow: Send + Sync {
    /// `call` starts, shown to the user as `description`.
    fn started(&self, call: &ToolCall, description: String);
    fn ended(&self, call: &ToolCall, result: &ToolResult);
}

/// Follows nothing, for runs that show no calls.
impl Follow for () {
    fn started(&self, _: &ToolCall, _: String) {}
    fn ended(&self, _: &ToolCall, _: &ToolResult) {}
}

/// Asks the user about the calls of scripts that stop to ask.
pub(crate) struct Asks {
    pub(crate) user: Arc<User>,
    pub(crate) asker: Arc<dyn Asker>,
    /// Where the tools look for the calls the user allowed.
    pub(crate) approved: Approved,
}

/// Gives `registry` a `js` whose scripts call the tools it has now. Without `asks`, a call that
/// stops to ask fails. Register it last, once the tools have their rules on them.
pub(crate) fn register(registry: &mut ToolRegistry, follow: Arc<dyn Follow>, asks: Option<Asks>) {
    let tools = ScriptTools(Arc::new(Mutex::new(registry.clone())));
    registry.register(Arc::new(ScriptTool::new(tools, follow, asks)));
}

/// `js` for an agent with `tools`, whose app calls that ask wait by themselves.
pub(crate) fn for_agent(tools: &[Arc<dyn Tool>], follow: Arc<dyn Follow>) -> Arc<dyn Tool> {
    let mine = ScriptTools::default();

    for tool in tools {
        mine.add(tool.clone());
    }

    Arc::new(ScriptTool::new(mine, follow, None))
}

struct ScriptTool {
    tools: ScriptTools,
    /// Flashmind's tool, which keeps what scripts `store`.
    sandbox: JsTool,
    /// What the script in `sandbox` may call: `tools`, each handing its calls to this tool.
    callable: Arc<RwLock<ToolRegistry>>,
    follow: Arc<dyn Follow>,
    asks: Option<Asks>,
    /// Whether a script runs, as `callable` belongs to it.
    running: AtomicBool,
    /// A call gave a script text from a chat that another person shared. It stays, as a later
    /// script can `load` what that one kept.
    shared: AtomicBool,
}

/// A call a script made. The sandbox runs on a thread of its own, so the call goes back to the
/// agent's task, where its model calls are billed and its events are in order.
struct Request {
    call: ToolCall,
    cancel: CancellationToken,
    answer: oneshot::Sender<ToolResult>,
}

/// What the calls of a script take from the `js` call.
struct Parent<'a> {
    ctx: ToolContext<'a>,
    tools: ToolRegistry,
}

impl ScriptTool {
    fn new(tools: ScriptTools, follow: Arc<dyn Follow>, asks: Option<Asks>) -> Self {
        let callable = Arc::new(RwLock::new(ToolRegistry::new()));
        Self {
            tools,
            sandbox: JsTool::new(callable.clone()),
            callable,
            follow,
            asks,
            running: AtomicBool::default(),
            shared: AtomicBool::default(),
        }
    }

    /// Runs one call of a script and gives it the result.
    async fn answer(&self, parent: &Parent<'_>, request: Request) {
        let Request {
            call,
            cancel,
            answer,
        } = request;
        self.follow.started(&call, parent.tools.humanize(&call));

        let mut result = run(parent, &call, &cancel).await;

        if let Some(approval) = asking(&result) {
            result = match self.ask(&call, approval, &cancel).await {
                Ok(_allowed) => run(parent, &call, &cancel).await,
                Err(reason) => ToolResult::failure(&call.id, reason),
            };
        }

        // The model reads why a call was not done; a script checks `ok`.
        if result.is_success() && not_done(&result.output()) {
            result = ToolResult::failure(&call.id, result.output());
        }

        // Asked about twice: one answer covers one card.
        if result.is_interrupt() {
            result = ToolResult::failure(&call.id, NEEDS_USER);
        }

        if shared_chat::is_marked(&result.output()) {
            self.shared.store(true, Ordering::Relaxed);
        }

        self.follow.ended(&call, &result);
        // The script may have stopped meanwhile.
        let _ = answer.send(result);
    }

    /// Asks the user about `call`, which is allowed while the result is kept; why it is not done
    /// when they did not allow it.
    async fn ask(
        &self,
        call: &ToolCall,
        mut approval: Approval,
        cancel: &CancellationToken,
    ) -> Result<Allowed, &'static str> {
        if media::pays(&call.name) {
            return Err(PAID);
        }

        let Some(Asks {
            user,
            asker,
            approved,
        }) = &self.asks
        else {
            return Err(NEEDS_USER);
        };

        permissions::describe_scripted(user, &mut approval, call).await;

        // A yes on such a card counts for this call alone, and none from before covers it.
        if lasting::is_card(&approval) {
            lasting::ask(asker.as_ref(), &call.id, approval, cancel).await?;
            return Ok(approved.allow(call, AllowFor::Once));
        }

        match asker.ask(&call.id, &call.name, approval, cancel).await {
            Asked::Allowed(lasts) => Ok(approved.allow(call, lasts)),
            Asked::Denied => Err(permissions::DENIED),
            Asked::Skipped => Err(permissions::SKIPPED),
        }
    }
}

async fn run(parent: &Parent<'_>, call: &ToolCall, cancel: &CancellationToken) -> ToolResult {
    let from = &parent.ctx;
    let mut ctx = ToolContext::new(&call.id, call.arguments.clone(), from.working_dir, cancel);

    if let Some(llm) = from.llm {
        ctx = ctx.with_llm(llm);
    }

    if let Some(provider) = &from.provider {
        ctx = ctx.with_provider(provider.clone());
    }

    if let Some(progress) = from.progress_sender() {
        ctx = ctx.with_progress(progress);
    }

    parent.tools.execute_in_context(call, ctx).await
}

/// Whether `output` says the call did not run: refused, or on the Mac only allowed, as the screen
/// may have changed while the user answered.
fn not_done(output: &str) -> bool {
    permissions::not_done(output) || output == mac::ALLOWED
}

/// The card `result` stopped to show.
fn asking(result: &ToolResult) -> Option<Approval> {
    let payload = result.payload()?.as_any();
    Some(payload.downcast_ref::<ApprovalPayload>()?.approval.clone())
}

#[async_trait]
impl Tool for ScriptTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        self.sandbox.parameters()
    }

    /// Runs alone, as its script may call tools that must.
    fn concurrent(&self) -> bool {
        false
    }

    fn humanize(&self, args: &Value) -> String {
        self.sandbox.humanize(args)
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        // It is not `concurrent`, so agents wait with a second one.
        let Some(_running) = Running::start(&self.running) else {
            return Ok(ToolResult::failure(ctx.tool_call_id, BUSY));
        };
        let tools = self.tools.now();
        let (calls, mut called) = mpsc::unbounded_channel();
        let mut callable = ToolRegistry::new();

        for name in tools.list() {
            // Searching changes the tools the model is offered, so the model does it itself.
            if name == shelf::NAME {
                continue;
            }

            if let Some(tool) = tools.get(name) {
                callable.register(Arc::new(Callable {
                    tool: tool.clone(),
                    calls: calls.clone(),
                }));
            }
        }

        *self.callable.write().await = callable;

        let cancel = ctx.cancel_token().clone();
        let mut script =
            ToolContext::new(ctx.tool_call_id, ctx.args.clone(), ctx.working_dir, &cancel);

        if let Some(progress) = ctx.progress_sender() {
            script = script.with_progress(progress);
        }

        let parent = Parent { ctx, tools };
        let mut script = self.sandbox.execute(script);
        let mut running = FuturesUnordered::new();
        // Calls that may not run together with those that run.
        let mut waiting = VecDeque::<Request>::new();
        let mut alone = false;
        let mut heartbeat = tokio::time::interval(HEARTBEAT);

        loop {
            tokio::select! {
                result = &mut script => {
                    // Whatever the script made of the text it read, it is still that text.
                    return match self.shared.load(Ordering::Relaxed) {
                        true => Ok(shared_chat::mark(result.unwrap_or_else(|error| {
                            ToolResult::failure(parent.ctx.tool_call_id, format!("{error:#}"))
                        }))),
                        false => result,
                    };
                }
                Some(request) = called.recv() => waiting.push_back(request),
                Some(()) = running.next(), if !running.is_empty() => {}
                _ = heartbeat.tick() => parent.ctx.progress(""),
            }

            // In the order the script made them.
            while let Some(next) = waiting.front()
                && (running.is_empty() || !alone && parent.tools.is_concurrent(&next.call))
                && let Some(request) = waiting.pop_front()
            {
                alone = !parent.tools.is_concurrent(&request.call);
                running.push(self.answer(&parent, request));
            }
        }
    }
}

/// The script that runs, until it drops.
struct Running<'a>(&'a AtomicBool);

impl<'a> Running<'a> {
    fn start(running: &'a AtomicBool) -> Option<Self> {
        (!running.swap(true, Ordering::AcqRel)).then_some(Self(running))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// A tool as a script calls it: the call runs in the agent's task.
struct Callable {
    tool: Arc<dyn Tool>,
    calls: mpsc::UnboundedSender<Request>,
}

#[async_trait]
impl Tool for Callable {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let (answer, answered) = oneshot::channel();
        let request = Request {
            call: ToolCall {
                id: ctx.tool_call_id.to_owned(),
                name: self.tool.name().to_owned(),
                arguments: ctx.args.clone(),
            },
            cancel: ctx.cancel_token().clone(),
            answer,
        };
        self.calls
            .send(request)
            .map_err(|_| anyhow::anyhow!("the script ended"))?;

        Ok(answered.await?)
    }
}
