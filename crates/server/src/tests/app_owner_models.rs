use super::*;
use crate::{
    account::instance::InstanceConfig,
    agent::models::ModelChoices,
    app::ServerTools,
    store::{Store, TestDb},
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, ModelInfo, Provider,
};
use iroh::SecretKey;
use std::sync::Arc;

/// A provider that lists one model, `vendor/fast`.
struct Lists;

#[async_trait]
impl LlmProvider for Lists {
    fn name(&self) -> &str {
        "stub"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        Some(vec![ModelInfo {
            id: "vendor/fast".into(),
            name: None,
            context_length: None,
            max_completion_tokens: None,
            capabilities: Default::default(),
            categories: Vec::new(),
            created_at: None,
            pricing: Default::default(),
            image: Default::default(),
        }])
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        Box::pin(async_stream::stream! {
            yield Err(anyhow::anyhow!("not used"));
        })
    }
}

fn app(store: Store, instance: Option<InstanceConfig>) -> Arc<App> {
    let default = "openrouter:vendor/default".parse().expect("a model name");
    App::new(
        store,
        Arc::new(Lists),
        AgentLlmConfig::new("openrouter:vendor/default".parse().expect("a model name")),
        ServerTools {
            instance,
            ..ServerTools::default()
        },
        ModelChoices::only(default),
    )
}

async fn user(app: &Arc<App>) -> Arc<User> {
    app.sign_in(&SecretKey::generate().public())
        .await
        .expect("signing in")
        .expect("admitted")
        .user
}

#[test]
fn model_ids_are_openrouter_ids() {
    let name = |id: &str| openrouter_model(id).map(|model| model.to_string());
    assert_eq!(
        name(" vendor/x ").ok().as_deref(),
        Some("openrouter:vendor/x")
    );
    assert_eq!(
        name("openrouter:vendor/x").ok().as_deref(),
        Some("openrouter:vendor/x")
    );

    for bad in ["", "model", "vendor/a b"] {
        assert!(name(bad).is_err(), "{bad:?}");
    }

    assert_eq!(
        TurnKind::try_from(ModelUse::Voice).ok(),
        Some(TurnKind::Voice)
    );
    assert!(TurnKind::try_from(ModelUse::Unknown).is_err());
}

#[tokio::test]
async fn the_owner_picks_listed_models_that_outlive_a_restart() {
    let db = TestDb::new().await.expect("a test database");
    let app = app(
        db.store().await.expect("a store"),
        Some(InstanceConfig::default()),
    );
    let owner = user(&app).await;

    let models = app.owner_models(&owner).await.expect("models");
    assert!(models.can_change);
    assert_eq!(models.chat.model, "vendor/default");
    assert!(!models.chat.picked);

    let models = app
        .set_owner_model(&owner, ModelUse::Chat, Some("vendor/fast"))
        .await
        .expect("a listed model");
    assert_eq!(models.chat.model, "vendor/fast");
    assert_eq!(models.chat.default, "vendor/default");
    assert!(models.chat.picked && !models.voice.picked);
    assert_eq!(app.model_for(TurnKind::Chat).name(), "vendor/fast");

    let unlisted = app
        .set_owner_model(&owner, ModelUse::Voice, Some("vendor/gone"))
        .await;
    assert!(matches!(unlisted, Err(ApiError::BadRequest { .. })));
    assert!(app.owner_pick(TurnKind::Voice).is_none());

    // A restart reads the pick back.
    let again = self::app(
        db.store().await.expect("a store"),
        Some(InstanceConfig::default()),
    );
    again.load_owner_models().await.expect("loading picks");
    assert_eq!(again.model_for(TurnKind::Chat).name(), "vendor/fast");

    let models = app
        .set_owner_model(&owner, ModelUse::Chat, None)
        .await
        .expect("back to the default");
    assert_eq!(models.chat.model, "vendor/default");
    assert!(!models.chat.picked);
}

#[tokio::test]
async fn a_server_for_many_has_no_owner_to_pick() {
    let db = TestDb::new().await.expect("a test database");
    let app = app(db.store().await.expect("a store"), None);
    let someone = user(&app).await;

    let models = app.owner_models(&someone).await.expect("models");
    assert!(!models.can_change);
    let picked = app
        .set_owner_model(&someone, ModelUse::Chat, Some("vendor/fast"))
        .await;
    assert!(matches!(picked, Err(ApiError::Unauthorized {})));
}
