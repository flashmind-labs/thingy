//! API tests for custom bot CRUD and validation.

use super::{create_bot, delete_bot, list_bots, update_bot};
use crate::{
    agent::models::ModelChoices,
    api::router::Cx,
    app::{App, ServerTools},
    protocol::{ApiError, CreateBot, DeleteBot, DeviceKind, ListBots, UpdateBot},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, FinishReason, LlmProvider, Provider,
    StreamEvent,
};
use iroh::SecretKey;
use std::sync::Arc;

struct Silent;

#[async_trait]
impl LlmProvider for Silent {
    fn name(&self) -> &str {
        "test"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("ok".into()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

async fn setup() -> (TestDb, Cx) {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let app = App::new(
        store,
        Arc::new(Silent),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools::default(),
        ModelChoices::only("openai:test".parse().unwrap()),
    );
    let key = SecretKey::generate().public();
    let signed_in = app.sign_in(&key).await.unwrap().expect("expected sign-in");
    let cx = Cx {
        app,
        user: signed_in.user,
        device: DeviceKind::Desktop {},
        primary: true,
        key,
        server: SecretKey::generate().public(),
        platform: None,
    };
    (db, cx)
}

#[tokio::test]
async fn bot_api_round_trip() {
    let (_db, cx) = setup().await;
    let bot = create_bot(
        cx.clone(),
        CreateBot {
            name: "Research Scout".into(),
            description: "Finds weekly releases".into(),
            instructions: "Track releases and summarize concisely.".into(),
            avatar_color: Some("mint".into()),
            model: None,
            apps: vec![],
            mcp_servers: vec![],
            builtin_tools: vec!["memory".into(), "web".into()],
        },
    )
    .await
    .unwrap();

    assert_eq!(bot.name, "Research Scout");
    assert_eq!(bot.avatar_color, "mint");

    let listed = list_bots(cx.clone(), ListBots {}).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, bot.id);

    let updated = update_bot(
        cx.clone(),
        UpdateBot {
            id: bot.id.clone(),
            name: Some("Release Scout".into()),
            description: None,
            instructions: None,
            avatar_color: None,
            model: None,
            clear_model: false,
            apps: Some(vec!["github".into()]),
            mcp_servers: None,
            builtin_tools: None,
            enabled: Some(false),
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "Release Scout");
    assert_eq!(updated.apps, vec!["github"]);
    assert!(!updated.enabled);

    // Rejects unknown model ids.
    let bad = create_bot(
        cx.clone(),
        CreateBot {
            name: "Bad Model".into(),
            description: String::new(),
            instructions: "test".into(),
            avatar_color: None,
            model: Some("nonexistent/model-id".into()),
            apps: vec![],
            mcp_servers: vec![],
            builtin_tools: vec![],
        },
    )
    .await;
    assert!(matches!(bad, Err(ApiError::BadRequest { .. })));

    delete_bot(cx.clone(), DeleteBot { id: bot.id })
        .await
        .unwrap();
    assert!(list_bots(cx, ListBots {}).await.unwrap().is_empty());
}
