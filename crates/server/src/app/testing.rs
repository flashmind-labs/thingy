//! A test app with a database and iroh, and a fake Mac linked to it.

use crate::{
    agent::models::ModelChoices,
    api::peer,
    app::{App, ServerTools},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use iroh::{SecretKey, protocol::Router};
use std::sync::Arc;

/// The model of tests that never run a turn.
pub(crate) struct NoModel;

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

pub(crate) struct Linked {
    pub _db: TestDb,
    pub app: Arc<App>,
    pub _router: Router,
}

/// An app on `model` with `tools`, serving iroh on this machine.
pub(crate) async fn linked(model: Arc<dyn LlmProvider>, tools: ServerTools) -> Linked {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = App::new(
        store,
        model,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        tools,
        ModelChoices::only("openai:test".parse().expect("a model name")),
    );
    let endpoint = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the server's endpoint binds");
    let router = peer::serve(endpoint, axum::Router::new(), app.clone());
    Linked {
        _db: db,
        app,
        _router: router,
    }
}
