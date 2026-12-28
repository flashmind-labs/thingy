//! What the server's end-to-end tests share.

use async_trait::async_trait;
use flashmind::types::{CompletionRequest, CompletionStream, LlmProvider, Provider};

/// The model of tests that never run a turn.
pub struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}
