use super::*;
use crate::{
    protocol::{ProviderRouting, RoutingQuantization, RoutingSort},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, Message, Provider, StreamEvent,
};
use futures::StreamExt;
use serde_json::json;
use std::sync::{Arc, Mutex};

/// A provider that keeps the routing each call went out with.
#[derive(Default)]
struct Recorder {
    routing: Mutex<Vec<Option<ProviderPreferences>>>,
}

#[async_trait]
impl LlmProvider for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }

    fn provider(&self) -> Provider {
        Provider::OpenRouter
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.routing
            .lock()
            .unwrap()
            .push(request.provider_preferences.clone());
        Box::pin(async_stream::stream! {
            yield Ok(StreamEvent::ContentDelta("hi".to_owned()));
            yield Ok(StreamEvent::Finished(FinishReason::Stop));
        })
    }
}

fn request(user: &str, model: &str, routing: ProviderPreferences) -> CompletionRequest {
    let mut request = CompletionRequest::new(model.parse().unwrap(), vec![Message::user("hi")]);
    request.user = Some(user.to_owned());
    request.provider_preferences = Some(routing);
    request
}

#[tokio::test]
async fn a_users_saved_routing_replaces_the_requests_for_that_model_only() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let mine = ProviderRouting {
        quantizations: vec![RoutingQuantization::Fp8],
        ignore: vec!["Slow".into()],
        ..Default::default()
    };
    store
        .set_provider_routing("alice", "vendor/model", Some(&mine))
        .await
        .unwrap();
    let server = ProviderPreferences {
        order: vec!["Fast".into()],
        zdr: Some(true),
        data_collection: Some("deny".into()),
        ..Default::default()
    };
    let inner = Arc::new(Recorder::default());
    let routed = Routed::new(inner.clone(), store.clone(), server.clone());

    for call in [
        request("alice", "openrouter:vendor/model", server.clone()),
        request("bob", "openrouter:vendor/model", server.clone()),
        request("alice", "openrouter:vendor/other", server.clone()),
    ] {
        let events: Vec<_> = routed.complete(call).collect().await;
        assert_eq!(events.len(), 2, "every event is passed on");
    }

    let sent = inner.routing.lock().unwrap().clone();
    let alice = sent[0].clone().unwrap();
    assert_eq!(alice.ignore, ["Slow"]);
    assert!(alice.order.is_empty());
    // Settings has no data collection: it stays as the server has it.
    assert_eq!(alice.data_collection.as_deref(), Some("deny"));
    for other in &sent[1..] {
        assert_eq!(other.as_ref().unwrap().order, ["Fast"]);
    }
}

#[test]
fn settings_and_openrouter_routing_convert_both_ways() {
    let defaults = ProviderPreferences {
        data_collection: Some("deny".into()),
        ..Default::default()
    };
    let routing = ProviderRouting {
        zdr: Some(false),
        quantizations: vec![RoutingQuantization::Fp6, RoutingQuantization::Unknown],
        sort: Some(RoutingSort::Latency),
        allow_fallbacks: None,
        order: vec!["A".into()],
        only: Vec::new(),
        ignore: vec!["B".into()],
    };
    let sent = preferences(&routing, &defaults);
    assert_eq!(sent.data_collection.as_deref(), Some("deny"));
    assert_eq!(
        serde_json::to_value(&sent.quantizations).unwrap(),
        json!(["fp6", "unknown"])
    );
    assert_eq!(from_preferences(&sent), routing);
}

#[test]
fn a_routing_with_a_provider_twice_or_both_allowed_and_ignored_is_refused() {
    let ok = ProviderRouting {
        order: vec!["A".into()],
        only: vec!["A".into()],
        ..Default::default()
    };
    assert_eq!(refusal(&ok), None);
    let twice = ProviderRouting {
        ignore: vec!["A".into(), "A".into()],
        ..Default::default()
    };
    assert!(refusal(&twice).unwrap().contains("twice"));
    let both = ProviderRouting {
        only: vec!["A".into()],
        ignore: vec!["A".into()],
        ..Default::default()
    };
    assert!(refusal(&both).unwrap().contains("both"));
    let quantization = ProviderRouting {
        quantizations: vec![RoutingQuantization::Fp8, RoutingQuantization::Fp8],
        ..Default::default()
    };
    assert!(refusal(&quantization).unwrap().contains("fp8"));
}

#[test]
fn endpoints_are_marked_by_the_zero_data_retention_list() {
    let endpoint = |model: &str,
                    provider: &str,
                    tag: &str,
                    quantization: Option<&str>,
                    tools: bool| {
        serde_json::from_value::<endpoints::Endpoint>(json!({
            "model_id": model,
            "provider_name": provider,
            "tag": tag,
            "quantization": quantization,
            "supported_parameters": if tools { vec!["tools", "temperature"] } else { vec!["temperature"] },
            "pricing": { "prompt": "0.0000002", "completion": "0.000001" },
            "uptime_last_1d": 99.5,
            "context_length": 131072,
        }))
        .unwrap()
    };
    let listed = vec![
        endpoint("vendor/model", "Zeta", "zeta/fp8", Some("fp8"), true),
        endpoint("vendor/model", "Alpha", "alpha", None, false),
    ];
    let zdr = vec![
        endpoint("vendor/model", "Zeta", "zeta/fp8", Some("fp8"), true),
        endpoint("vendor/other", "Alpha", "alpha", None, true),
    ];

    let shown = endpoints::merge("vendor/model", listed, Some(zdr));
    let summary: Vec<_> = shown
        .iter()
        .map(|e| (e.provider.as_str(), e.quantization.as_str(), e.tools, e.zdr))
        .collect();
    assert_eq!(
        summary,
        [
            ("Alpha", "unknown", false, Some(false)),
            ("Zeta", "fp8", true, Some(true))
        ]
    );
    assert!((shown[1].input_price.unwrap() - 0.2).abs() < 1e-9);
    assert!((shown[1].output_price.unwrap() - 1.0).abs() < 1e-9);

    // Without the list nothing is known about retention.
    let unknown = endpoints::merge(
        "vendor/model",
        vec![endpoint("vendor/model", "Zeta", "zeta", None, true)],
        None,
    );
    assert_eq!(unknown[0].zdr, None);
}

#[tokio::test]
async fn each_use_case_goes_out_with_the_routing_saved_for_its_model() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let server = ProviderPreferences {
        zdr: Some(true),
        data_collection: Some("deny".into()),
        ..Default::default()
    };
    let saved = |provider: &str| ProviderRouting {
        zdr: Some(true),
        only: vec![provider.into()],
        ..Default::default()
    };

    // Chat, live and the memory keeper each on their own model.
    for (model, provider) in [
        ("vendor/chat", "ChatHost"),
        ("vendor/live", "LiveHost"),
        ("vendor/keeper", "KeeperHost"),
    ] {
        store
            .set_provider_routing("alice", model, Some(&saved(provider)))
            .await
            .unwrap();
    }

    let inner = Arc::new(Recorder::default());
    let routed = Routed::new(inner.clone(), store.clone(), server.clone());
    let chat = request("alice", "openrouter:vendor/chat", server.clone());
    let live = request("alice", "openrouter:vendor/live", server.clone());
    // Background work names no user on its request, only the billed one.
    let mut keeper = request("alice", "openrouter:vendor/keeper", server.clone());
    keeper.user = None;
    let unsaved = request("alice", "openrouter:vendor/triage", server.clone());

    routed.complete(chat).count().await;
    routed.complete(live).count().await;
    crate::agent::metering::billed_to("alice", async { routed.complete(keeper).count().await })
        .await;
    routed.complete(unsaved).count().await;

    let sent = inner.routing.lock().unwrap().clone();
    let only: Vec<Vec<String>> = sent
        .iter()
        .map(|routing| routing.clone().unwrap().only)
        .collect();
    assert_eq!(
        only,
        [
            vec!["ChatHost".to_owned()],
            vec!["LiveHost".to_owned()],
            vec!["KeeperHost".to_owned()],
            Vec::new(),
        ]
    );

    // Saved or not, every call keeps to zero data retention and denies
    // data collection.
    for routing in sent.iter().flatten() {
        assert_eq!(routing.zdr, Some(true));
        assert_eq!(routing.data_collection.as_deref(), Some("deny"));
    }
}
