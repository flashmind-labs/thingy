use super::*;
use crate::memory::memories::embeddings::{
    EmbedderConfig, Embedders, GEMINI_EMBEDDING_2, TEXT_EMBEDDING_3_SMALL,
};
use axum::{
    Json, Router,
    http::{HeaderMap, Uri},
};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

/// Google answering every call with a vector of `numbers` numbers.
async fn google(numbers: usize) -> (GoogleEmbedding, Seen) {
    let seen = Seen::default();
    let calls = seen.clone();
    let answer = move |uri: Uri, headers: HeaderMap, Json(body): Json<Value>| async move {
        let key = headers["x-goog-api-key"].to_str().unwrap().to_owned();
        calls.lock().unwrap().push((uri.to_string(), key, body));
        Json(json!({
            "embedding": { "values": vec![0.5; numbers] },
            "usageMetadata": { "promptTokenCount": 7 },
        }))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1beta", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });

    let embedding = GoogleEmbedding::new("google-key".into(), &GEMINI_EMBEDDING_2)
        .unwrap()
        .with_base_url(base);
    (embedding, seen)
}

#[tokio::test]
async fn each_text_and_page_goes_to_google_alone_with_the_key_in_a_header() {
    let (embedding, seen) = google(3072).await;

    let vectors = embedding.embed_batch(&["one", "two"]).await.unwrap();
    embedding.embed_page(b"%PDF").await.unwrap();

    assert_eq!(vectors.len(), 2);
    let part = |part: Value| {
        (
            "/v1beta/models/gemini-embedding-2:embedContent".to_owned(),
            "google-key".to_owned(),
            json!({ "content": { "parts": [part] } }),
        )
    };
    assert_eq!(
        *seen.lock().unwrap(),
        [
            part(json!({ "text": "one" })),
            part(json!({ "text": "two" })),
            part(json!({ "inline_data": { "mime_type": "application/pdf", "data": "JVBERg==" } })),
        ]
    );
}

#[tokio::test]
async fn a_vector_of_another_size_is_refused() {
    let (embedding, _) = google(768).await;
    assert!(embedding.embed("one").await.is_err());
}

#[test]
fn google_makes_no_other_makers_models() {
    assert!(GoogleEmbedding::new("google-key".into(), &TEXT_EMBEDDING_3_SMALL).is_none());
}

#[test]
fn the_connected_keys_decide_the_models_and_the_default() {
    let embedders = |google: bool, openai: bool, openrouter: bool, configured: Option<&str>| {
        let settings = EmbedderConfig {
            openai_key: openai.then(|| "openai-key".to_owned()),
            google_key: google.then(|| "google-key".into()),
            embedding_model: configured.map(str::to_owned),
            ..EmbedderConfig::default()
        };
        Embedders::from_settings(&settings, openrouter.then_some("openrouter-key"))
    };
    let gemini = GEMINI_EMBEDDING_2.id;

    let alone = embedders(true, false, false, None).unwrap();
    assert_eq!((alone.models.len(), alone.default.id), (1, gemini));
    assert!(alone.models[0].direct && alone.models[0].pages.is_some());

    let with_openai = embedders(true, true, false, None).unwrap();
    assert_eq!(
        (with_openai.models.len(), with_openai.default.id),
        (3, gemini)
    );

    let with_openrouter = embedders(true, false, true, None).unwrap();
    let direct: Vec<&str> = with_openrouter
        .models
        .iter()
        .filter(|embedder| embedder.direct)
        .map(|embedder| embedder.model.id)
        .collect();
    assert_eq!((with_openrouter.models.len(), direct), (6, vec![gemini]));

    let openai_alone = embedders(false, true, false, None).unwrap();
    assert_eq!(openai_alone.default.id, TEXT_EMBEDDING_3_SMALL.id);

    // A configured model whose provider is gone gives way; one that never was is refused.
    let gone = embedders(true, false, false, Some("cohere/embed-5-pro")).unwrap();
    assert_eq!(gone.default.id, gemini);
    assert!(embedders(true, false, false, Some("no/such")).is_err());
    assert!(embedders(false, false, false, None).unwrap().is_empty());
}
