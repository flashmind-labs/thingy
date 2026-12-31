//! Derives a server-scoped provider cache session ID for each completion.
//! Each chat and each spawned sub-agent keeps its own ID across steps and turns,
//! while one-off background calls share an ID per job and agent.

use super::{
    forward::forward_llm,
    metering::{Work, current_work},
};
use flashmind::types::{CompletionRequest, CompletionStream, LlmProvider, ModelInfo, SessionId};
use iroh::EndpointId;
use std::sync::Arc;
use uuid::Uuid;

/// A provider that stamps each completion with a scoped cache session ID.
pub struct SharedCacheSessions {
    inner: Arc<dyn LlmProvider>,
    /// Namespace for derived session IDs, from the server's key.
    server: Uuid,
}

impl SharedCacheSessions {
    pub fn new(inner: Arc<dyn LlmProvider>, server: &EndpointId) -> Self {
        Self {
            inner,
            server: Uuid::new_v5(&Uuid::NAMESPACE_OID, server.as_bytes()),
        }
    }

    fn session(&self, request: &CompletionRequest, work: Work) -> SessionId {
        let mut key = Vec::with_capacity(128);

        if let Some(user) = &request.user {
            key.extend_from_slice(user.as_bytes());
        }

        key.push(0);
        key.extend_from_slice(request.model.name().as_bytes());
        key.push(0);

        match &request.session_id {
            Some(conversation) => {
                key.extend_from_slice(b"conversation");
                key.push(0);
                key.extend_from_slice(conversation.as_str().as_bytes());
            }
            None => {
                key.extend_from_slice(b"work");
                key.push(0);

                if let Some(job) = work.job {
                    key.extend_from_slice(Into::<&'static str>::into(job).as_bytes());
                }

                key.push(0);

                if let Some(agent) = work.agent {
                    key.extend_from_slice(Into::<&'static str>::into(agent).as_bytes());
                }
            }
        }

        Uuid::new_v5(&self.server, &key).into()
    }
}

forward_llm!(SharedCacheSessions {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn complete(&self, mut request: CompletionRequest) -> CompletionStream {
        // Set here rather than by each caller, so it follows the user and model
        // the request is finally sent with.
        request.session_id = Some(self.session(&request, current_work()));
        self.inner.complete(request)
    }
});
