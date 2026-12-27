use super::*;
use crate::{
    protocol::{ModelPrivacy, ProviderRouting, RoutingQuantization},
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, CompletionStream, FinishReason, LlmProvider, Message, Provider, StreamEvent,
};
use futures::StreamExt;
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

#[tokio::test]
async fn the_privacy_a_user_saved_goes_over_every_models_routing() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let server = ProviderPreferences {
        order: vec!["Fast".into()],
        zdr: Some(true),
        data_collection: Some("deny".into()),
        ..Default::default()
    };
    let mine = ProviderRouting {
        zdr: Some(true),
        only: vec!["Host".into()],
        ..Default::default()
    };
    store
        .set_provider_routing("alice", "vendor/routed", Some(&mine))
        .await
        .unwrap();
    store
        .set_model_privacy(
            "alice",
            ModelPrivacy {
                zdr: false,
                deny_data_collection: false,
            },
        )
        .await
        .unwrap();
    let inner = Arc::new(Recorder::default());
    let routed = Routed::new(inner.clone(), store.clone(), server.clone());
    let mut bare = request("alice", "openrouter:vendor/bare", server.clone());
    bare.provider_preferences = None;

    for call in [
        request("alice", "openrouter:vendor/routed", server.clone()),
        request("alice", "openrouter:vendor/other", server.clone()),
        bare,
        request("alice", "openai:gpt", server.clone()),
        request("bob", "openrouter:vendor/other", server.clone()),
    ] {
        routed.complete(call).count().await;
    }

    let sent = inner.routing.lock().unwrap().clone();
    let asked = |at: usize| {
        let routing = sent[at].as_ref().unwrap();
        (routing.zdr, routing.data_collection.as_deref())
    };

    for at in 0..3 {
        assert_eq!(asked(at), (Some(false), Some("allow")), "call {at}");
    }

    // The rest of each routing stays.
    assert_eq!(sent[0].as_ref().unwrap().only, ["Host"]);
    assert_eq!(sent[1].as_ref().unwrap().order, ["Fast"]);
    assert_eq!(sent[2].as_ref().unwrap().order, ["Fast"]);
    // A ChatGPT plan call takes no OpenRouter routing, and Bob saved nothing.
    assert!(sent[3].is_none());
    assert_eq!(asked(4), (Some(true), Some("deny")));
}
