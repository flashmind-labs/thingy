//! Counts every model call's tokens and cost against the user it ran for,
//! and against the chat it worked for when it ran inside one's work.

use super::{forward::forward_llm, shared_chat};
use crate::{
    protocol::{AgentName, ModelUse},
    store::Store,
};
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, ModelInfo, ModelPricing, StreamEvent,
    TokenUsage,
};
use futures::{FutureExt, StreamExt, future::BoxFuture};
use rust_decimal::prelude::ToPrimitive;
use std::{collections::HashMap, future::Future, sync::Arc};
use tokio::{sync::watch, time::Instant};
use uuid::Uuid;

tokio::task_local! {
    /// The user a call is billed to when its request names none.
    static BILLED_TO: String;
}

/// Runs `work` with its model calls counted for `user`.
pub async fn billed_to<F: Future>(user: &str, work: F) -> F::Output {
    BILLED_TO.scope(user.to_owned(), work).await
}

/// The user calls in this task are billed to, when one is set.
pub fn billed_user() -> Option<String> {
    BILLED_TO.try_with(String::clone).ok()
}

tokio::task_local! {
    /// The chat a call works for, when it runs inside its turn or its upkeep.
    static CHARGED_TO: Charge;
    /// What a call does and which agent makes it, kept with it in `model_calls`.
    static WORK: Work;
}

/// What a task's model calls are done for, and by which agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Work {
    pub job: Option<ModelUse>,
    pub agent: Option<AgentName>,
}

/// Runs `work` with its model calls kept as done for `job`. Agents it starts
/// and calls routed later keep it; other tasks it spawns do not.
pub async fn for_job<F: Future>(job: ModelUse, work: F) -> F::Output {
    let scope = Work {
        job: Some(job),
        ..current_work()
    };

    WORK.scope(scope, work).await
}

/// Runs `work` with its model calls kept as made by `agent`, as `for_job` does for the job.
pub async fn as_agent<F: Future>(agent: AgentName, work: F) -> F::Output {
    let scope = Work {
        agent: Some(agent),
        ..current_work()
    };

    WORK.scope(scope, work).await
}

/// `work` with its model calls counted as this task's, for when another task runs it.
pub fn carry_metering<T: Send + 'static>(work: BoxFuture<'static, T>) -> BoxFuture<'static, T> {
    let mut work = WORK.scope(current_work(), work).boxed();

    if let Ok(charge) = CHARGED_TO.try_with(Charge::clone) {
        work = CHARGED_TO.scope(charge, work).boxed();
    }

    match billed_user() {
        Some(user) => BILLED_TO.scope(user, work).boxed(),
        None => work,
    }
}

/// The job and agent of this task's calls.
pub fn current_work() -> Work {
    WORK.try_with(|work| *work).unwrap_or_default()
}

/// Calls `call` within `work`, for a call made after its task's scope ended,
/// such as from a stream or another task.
pub fn with_work<T>(work: Work, call: impl FnOnce() -> T) -> T {
    WORK.sync_scope(work, call)
}

/// A provider whose calls are kept as one piece of work, for agents that run
/// in tasks of their own. They count for the chat it was made in, too.
pub struct ForJob {
    inner: Arc<dyn LlmProvider>,
    user: String,
    work: Work,
    charge: Option<Charge>,
    heard: Option<watch::Sender<Instant>>,
}

impl ForJob {
    /// `user` is billed for the calls that name nobody, such as the agent's own compaction.
    pub fn new(inner: Arc<dyn LlmProvider>, work: Work, user: &str) -> Self {
        Self {
            inner,
            user: user.to_owned(),
            work,
            charge: CHARGED_TO.try_with(Charge::clone).ok(),
            heard: None,
        }
    }

    /// Sends `heard` the time of each thing the model streams, including what
    /// an agent keeps to itself, such as a tool call's arguments.
    pub fn heard_by(mut self, heard: watch::Sender<Instant>) -> Self {
        self.heard = Some(heard);
        self
    }
}

forward_llm!(ForJob {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        request.user.get_or_insert_with(|| self.user.clone());
        // Here, as the agent also compacts within a turn.
        shared_chat::drop_repeated_quotes(&mut request.messages);

        let call = || WORK.sync_scope(self.work, || self.inner.complete(request));

        let stream = match &self.charge {
            Some(charge) => CHARGED_TO.sync_scope(charge.clone(), call),
            None => call(),
        };

        match self.heard.clone() {
            Some(heard) => Box::pin(stream.inspect(move |_| {
                heard.send_replace(Instant::now());
            })),
            None => stream,
        }
    }
});

/// The chat work is for, and which of its work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charge {
    pub chat: Uuid,
    pub work: ChatWork,
}

/// What a chat's model call was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatWork {
    /// A turn, by its run id.
    Turn(String),
    /// Upkeep beside its turns, such as compacting it or writing its title.
    Background,
}

impl ChatWork {
    /// The run id it is kept under: `""` for background work.
    pub fn run_id(&self) -> &str {
        match self {
            Self::Turn(run) => run,
            Self::Background => "",
        }
    }
}

impl Charge {
    pub fn turn(chat: Uuid, run: &str) -> Self {
        Self {
            chat,
            work: ChatWork::Turn(run.to_owned()),
        }
    }

    pub fn background(chat: Uuid) -> Self {
        Self {
            chat,
            work: ChatWork::Background,
        }
    }
}

/// Runs `work` with its model calls also counted for the chat in `charge`.
/// Calls in tasks it spawns are counted only for the user, unless made through [`ForJob`].
pub async fn charged_to<F: Future>(charge: Charge, work: F) -> F::Output {
    CHARGED_TO.scope(charge, work).await
}

/// One finished call: what it used and what that cost.
pub struct CallUsage {
    pub model: String,
    pub tokens: TokenUsage,
    /// USD, zero when the model is unpriced.
    pub cost: f64,
    /// The chat it worked for, if any.
    pub charge: Option<Charge>,
    /// The job it did, when its task set one.
    pub job: Option<ModelUse>,
    /// The agent that made it, when its task set one.
    pub agent: Option<AgentName>,
}

/// A provider that saves the usage each completion reports.
pub struct Metered {
    inner: Arc<dyn LlmProvider>,
    store: Store,
    /// Model prices, refreshed whenever `list_models` succeeds.
    prices: std::sync::RwLock<HashMap<String, ModelPricing>>,
}

impl Metered {
    pub async fn new(inner: Arc<dyn LlmProvider>, store: Store) -> Self {
        let models = inner.list_models().await;
        let prices = models
            .iter()
            .flatten()
            .map(|info| (info.id.clone(), info.pricing.clone()))
            .collect();
        Self {
            inner,
            store,
            prices: std::sync::RwLock::new(prices),
        }
    }
}

forward_llm!(Metered {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let models = self.inner.list_models().await?;
        let mut prices = self
            .prices
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Kept, not cleared: a member's list may leave out models others run on.
        for info in &models {
            prices.insert(info.id.clone(), info.pricing.clone());
        }
        Some(models)
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        // Name the billed user on the request too, so the provider's own
        // dashboard (OpenRouter's activity log) can split usage by user.
        if request.user.is_none() {
            request.user = BILLED_TO.try_with(String::clone).ok();
        }

        let Some(user) = request.user.clone() else {
            log::warn!(
                "model call with no user is not counted; model={}",
                request.model
            );
            return self.inner.complete(request);
        };
        let model = request.model.to_string();
        let charge = CHARGED_TO.try_with(Charge::clone).ok();
        let Work { job, agent } = current_work();
        let pricing = {
            let prices = self
                .prices
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            prices
                .get(request.model.name())
                .or_else(|| prices.get(&model))
                .cloned()
        };
        let store = self.store.clone();
        let mut usage: Option<TokenUsage> = None;
        let stream = self
            .inner
            .complete(request)
            .inspect(move |event| match event {
                // Some providers send running totals, so the last one counts.
                Ok(StreamEvent::Usage(tokens)) => usage = Some(tokens.clone()),
                Ok(StreamEvent::Finished(_)) => {
                    let Some(tokens) = usage.take() else {
                        return;
                    };
                    let cost = pricing
                        .as_ref()
                        .and_then(|pricing| tokens.cost(pricing))
                        .and_then(|cost| cost.to_f64())
                        .unwrap_or_default();
                    let call = CallUsage {
                        model: model.clone(),
                        tokens,
                        cost,
                        charge: charge.clone(),
                        job,
                        agent,
                    };
                    log_call(&user, &call);
                    let store = store.clone();
                    let user = user.clone();
                    tokio::spawn(async move {
                        if let Err(error) = store.add_token_usage(&user, &call).await {
                            log::warn!("unable to save token usage: {error}");
                        }

                        if let Err(error) = store.add_model_call(&user, &call).await {
                            log::warn!("unable to save the model call: {error}");
                        }

                        if let Some(charge) = &call.charge
                            && let Err(error) = store.add_chat_usage(&user, charge, &call).await
                        {
                            log::warn!(
                                "unable to save the chat's token usage: {error}; chat={}",
                                charge.chat
                            );
                        }
                    });
                }
                _ => {}
            });
        Box::pin(stream)
    }
});

/// Logs which provider served a finished call, for tracing a bad reply.
fn log_call(user: &str, call: &CallUsage) {
    let provider = call.tokens.provider.as_deref().unwrap_or("unknown");
    let served_as = call.tokens.response_model.as_deref().unwrap_or("unknown");

    match &call.charge {
        Some(charge) => log::info!(
            "model call served; provider={provider} model={} served_as={served_as} user={user} chat={} run={}",
            call.model,
            charge.chat,
            charge.work.run_id(),
        ),
        None => log::info!(
            "model call served; provider={provider} model={} served_as={served_as} user={user}",
            call.model,
        ),
    }
}
