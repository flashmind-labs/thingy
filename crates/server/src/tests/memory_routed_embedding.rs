use super::*;
use crate::{
    protocol::{ProviderRouting, RoutingQuantization},
    store::{TestDb, WORDS},
};

fn server() -> ProviderPreferences {
    ProviderPreferences {
        zdr: Some(true),
        data_collection: Some("deny".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn embedding_calls_go_out_with_the_routing_their_user_saved_for_the_model() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let mine = ProviderRouting {
        zdr: Some(true),
        quantizations: vec![RoutingQuantization::Fp16],
        only: vec!["Google".into()],
        ..Default::default()
    };
    store
        .set_provider_routing("alice", WORDS.id, Some(&mine))
        .await
        .unwrap();
    let embedder = RoutedEmbedding::new(SecretString::from("key"), &WORDS, server()).unwrap();

    let caller = |user: &str| Caller {
        user: user.to_owned(),
        store: store.clone(),
    };
    let alice = embedder.routing(Some(&caller("alice"))).await;
    let bob = embedder.routing(Some(&caller("bob"))).await;
    let nobody = embedder.routing(None).await;

    assert_eq!(alice.only, ["Google"]);
    assert_eq!(alice.data_collection.as_deref(), Some("deny"));
    assert!(bob.only.is_empty() && nobody.only.is_empty());
    assert_eq!((bob.zdr, nobody.zdr), (Some(true), Some(true)));

    // Inside `embedding_for`, the call knows whose it is.
    let inside = embedding_for("alice", &store, async {
        let caller = EMBEDDING_FOR.try_with(Caller::clone).ok();
        embedder.routing(caller.as_ref()).await
    })
    .await;
    assert_eq!(inside.only, ["Google"]);

    let body = request_body(WORDS.id, &["a", "b"], &alice, Some("alice"));
    assert_eq!(
        body,
        json!({
            "model": "test/words",
            "input": ["a", "b"],
            "user": "alice",
            "provider": {
                "only": ["Google"],
                "quantizations": ["fp16"],
                "data_collection": "deny",
                "zdr": true,
            },
        })
    );
}

#[test]
fn a_reply_keeps_its_provider_and_its_vectors_in_order() {
    let reply: Reply = serde_json::from_value(json!({
        "model": "google/gemini-embedding-2",
        "provider": "Google",
        "data": [
            { "embedding": [2.0], "index": 1 },
            { "embedding": [1.0], "index": 0 },
        ],
        "usage": { "prompt_tokens": 7, "total_tokens": 7, "cost": 0.0001 },
    }))
    .unwrap();

    assert_eq!(reply.provider.as_deref(), Some("Google"));
    assert_eq!(
        reply.usage.as_ref().map(|usage| usage.prompt_tokens),
        Some(7)
    );
    let mut data = reply.data;
    data.sort_by_key(|vector| vector.index);
    assert_eq!(data[0].embedding, [1.0]);
}
