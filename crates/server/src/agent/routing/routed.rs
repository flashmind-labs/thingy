//! The provider every model call goes through first: it sends the call
//! with the routing its user saved for its model.

use super::resolve;
use crate::{
    agent::{
        direct::DirectService,
        forward::forward_llm,
        metering::{billed_user, current_work, with_work},
        provider::Plan,
    },
    store::Store,
};
use flashmind::types::{
    CompletionRequest, CompletionStream, LlmProvider, ModelInfo, ProviderPreferences,
};
use futures::StreamExt;
use std::sync::Arc;

/// Routes each request as [`resolve`] says.
pub struct Routed {
    inner: Arc<dyn LlmProvider>,
    store: Store,
    /// What saved routing leaves out takes the server's routing.
    defaults: ProviderPreferences,
}

impl Routed {
    pub fn new(inner: Arc<dyn LlmProvider>, store: Store, defaults: ProviderPreferences) -> Self {
        Self {
            inner,
            store,
            defaults,
        }
    }
}

forward_llm!(Routed {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        let inner = self.inner.clone();
        let store = self.store.clone();
        let defaults = self.defaults.clone();
        let user = request.user.clone().or_else(billed_user);
        let work = current_work();

        Box::pin(async_stream::stream! {
            if Plan::of(&request.model).is_some() || DirectService::of(&request.model).is_some() {
                request.provider_preferences = None;
            } else {
                request.provider_preferences = resolve(
                    &store,
                    user.as_deref(),
                    request.model.name(),
                    request.provider_preferences.take(),
                    &defaults,
                )
                .await;
            }
            let mut stream = with_work(work, || inner.complete(request));

            while let Some(event) = stream.next().await {
                yield event;
            }
        })
    }
});
