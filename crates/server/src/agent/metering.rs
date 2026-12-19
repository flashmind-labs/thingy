//! Counts every model call's tokens and cost against the user it ran for,
//! and against the chat it worked for when it ran inside one's work.

use super::forward::forward_llm;
use crate::store::Store;
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, ModelInfo, ModelPricing, StreamEvent,
    TokenUsage,
};
use futures::StreamExt;
use rust_decimal::prelude::ToPrimitive;
use std::{collections::HashMap, future::Future, sync::Arc};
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
}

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
/// Calls in tasks it spawns are counted only for the user.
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
}

/// A provider that saves the usage each completion reports.
pub struct Metered {
    inner: Arc<dyn LlmProvider>,
    store: Store,
    /// Listed once at startup, which also serves `list_models`.
    models: Option<Vec<ModelInfo>>,
    prices: HashMap<String, ModelPricing>,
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
            models,
            prices,
        }
    }
}

forward_llm!(Metered {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.models.clone()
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
        let pricing = self.prices.get(request.model.name()).cloned();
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

#[cfg(test)]
#[path = "../tests/agent_metering.rs"]
mod tests;
