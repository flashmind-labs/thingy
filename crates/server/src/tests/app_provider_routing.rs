use super::*;
use crate::{
    agent::models::ModelChoices,
    app::ServerTools,
    protocol::{RoutingQuantization, RoutingSort},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Model, Provider,
    ProviderPreferences, ProviderSort, Quantization,
};
use iroh::SecretKey;
use std::{collections::HashMap, sync::Arc};

struct NoModel;

#[async_trait]
impl LlmProvider for NoModel {
    fn name(&self) -> &str {
        "none"
    }
    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }
    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("these tests make no model calls")
    }
}

/// The server's routing for the chat model, as a config would give it.
fn server_routing() -> ProviderPreferences {
    ProviderPreferences {
        order: vec!["Alpha".into(), "Beta".into()],
        quantizations: vec![Quantization::Fp8, Quantization::Other("unknown".into())],
        data_collection: Some("deny".into()),
        zdr: Some(true),
        sort: Some(ProviderSort::Throughput),
        ..Default::default()
    }
}

#[tokio::test]
async fn the_chat_models_routing_starts_as_the_servers_and_round_trips() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let model: Model = "openrouter:vendor/model".parse().unwrap();
    let mut llm = AgentLlmConfig::new(model.clone());
    llm.provider_preferences = Some(ProviderPreferences::default());
    let app = App::new(
        store.clone(),
        Arc::new(NoModel),
        llm,
        ServerTools::default(),
        ModelChoices::only(model.clone())
            .with_routing(HashMap::from([(model.clone(), server_routing())])),
    );
    let alice = app
        .sign_in(&SecretKey::generate().public())
        .await
        .unwrap()
        .unwrap()
        .user;

    // Nothing saved: the server's routing, read back as Settings shows it.
    let first = app.provider_routing(&alice, None).await.unwrap();
    assert_eq!(first.model, "vendor/model");
    assert!(!first.saved);
    assert_eq!(first.routing, first.server);
    assert_eq!(first.server.order, ["Alpha", "Beta"]);
    assert_eq!(
        first.server.quantizations,
        [RoutingQuantization::Fp8, RoutingQuantization::Unknown]
    );
    assert_eq!(
        (first.server.zdr, first.server.sort),
        (Some(true), Some(RoutingSort::Throughput))
    );

    // Saved, it is what calls to the model go out with.
    let mine = ProviderRouting {
        zdr: Some(true),
        quantizations: vec![RoutingQuantization::Fp4, RoutingQuantization::Bf16],
        sort: Some(RoutingSort::Price),
        allow_fallbacks: Some(false),
        order: vec!["Beta".into()],
        only: vec!["Beta".into(), "Gamma".into()],
        ignore: vec!["Delta".into()],
    };
    let saved = app
        .set_provider_routing(&alice, None, Some(mine.clone()))
        .await
        .unwrap();
    assert!(saved.saved);
    assert_eq!(saved.routing, mine);
    let sent = routing::resolve(
        &store,
        Some(alice.id()),
        "vendor/model",
        Some(server_routing()),
        &server_routing(),
    )
    .await
    .unwrap();
    let body = serde_json::to_value(&sent).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "order": ["Beta"],
            "only": ["Beta", "Gamma"],
            "quantizations": ["fp4", "bf16"],
            "allow_fallbacks": false,
            "data_collection": "deny",
            "zdr": true,
            "sort": "price",
            "ignore": ["Delta"],
        })
    );
    // Another user, or another model, keeps the server's.
    let other = routing::resolve(
        &store,
        Some("bob"),
        "vendor/model",
        Some(server_routing()),
        &server_routing(),
    )
    .await
    .unwrap();
    assert_eq!(other.order, server_routing().order);
    assert!(
        routing::resolve(
            &store,
            Some(alice.id()),
            "vendor/other",
            None,
            &server_routing()
        )
        .await
        .is_none()
    );

    // A broken routing is refused, and none goes back to the server's.
    let twice = ProviderRouting {
        only: vec!["Beta".into()],
        ignore: vec!["Beta".into()],
        ..Default::default()
    };
    assert!(matches!(
        app.set_provider_routing(&alice, None, Some(twice)).await,
        Err(ApiError::BadRequest { .. })
    ));
    let reset = app.set_provider_routing(&alice, None, None).await.unwrap();
    assert!(!reset.saved);
    assert_eq!(reset.routing, reset.server);

    // Privacy starts as the server's; saved, every model shows it.
    let mut privacy = app.model_privacy(&alice).await.unwrap();
    assert!(!privacy.zdr);
    privacy.deny_data_collection = true;
    let saved = app.set_model_privacy(&alice, privacy).await.unwrap();
    assert_eq!(saved, privacy);
    let shown = app.provider_routing(&alice, None).await.unwrap();
    assert_eq!(shown.server.zdr, Some(false));
    assert_eq!(shown.routing.zdr, Some(false));
}
