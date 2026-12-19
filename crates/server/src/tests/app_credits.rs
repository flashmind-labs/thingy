use super::*;
use axum::{Json, Router, http::StatusCode, routing::get};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// A local OpenRouter answering `/credits` and `/key` as given, counting the
/// requests it took.
async fn openrouter(
    credits: (StatusCode, Value),
    key: (StatusCode, Value),
) -> (String, Arc<AtomicUsize>) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = |answer: (StatusCode, Value), asked: Arc<AtomicUsize>| {
        get(move || {
            asked.fetch_add(1, Ordering::SeqCst);
            let (status, body) = answer.clone();
            async move { (status, Json(body)) }
        })
    };
    let app = Router::new()
        .route("/credits", counted(credits, asked.clone()))
        .route("/key", counted(key, asked.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("http://{address}"), asked)
}

fn key() -> Option<SecretString> {
    Some(SecretString::from("sk-or-test"))
}

fn ok(body: Value) -> (StatusCode, Value) {
    (StatusCode::OK, body)
}

#[tokio::test]
async fn the_balance_is_the_accounts_credits_less_its_usage() {
    let (api, asked) = openrouter(
        ok(json!({ "data": { "total_credits": 100.5, "total_usage": 25.75 } })),
        ok(json!({})),
    )
    .await;
    let credits = OpenRouterCredits::at(key(), &api);

    let read = credits.get().await;
    assert_eq!(read.remaining, Some(74.75));
    assert_eq!(read.used, Some(25.75));
    assert_eq!(read.total, Some(100.5));

    // A second window asking at once gets the same reading without a request.
    assert_eq!(credits.get().await, read);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_key_that_may_not_read_the_account_says_what_is_left_of_its_limit() {
    let (api, _) = openrouter(
        (
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "Only management keys can perform this operation" } }),
        ),
        ok(json!({ "data": { "label": "sk-or-v1-x", "limit": 50, "limit_remaining": 12.34, "usage": 37.66 } })),
    )
    .await;

    let read = OpenRouterCredits::at(key(), &api).get().await;
    assert_eq!(read.remaining, Some(12.34));
    assert_eq!(read.total, Some(50.0));
}

#[tokio::test]
async fn a_key_without_a_limit_has_no_balance() {
    let (api, _) = openrouter(
        (StatusCode::FORBIDDEN, json!({})),
        ok(json!({ "data": { "limit": null, "limit_remaining": null, "usage": 3.5 } })),
    )
    .await;

    let read = OpenRouterCredits::at(key(), &api).get().await;
    assert_eq!(read.remaining, None);
    assert_eq!(read.used, Some(3.5));
}

#[tokio::test]
async fn a_failed_read_or_no_key_has_no_balance() {
    let (api, asked) = openrouter(
        (StatusCode::INTERNAL_SERVER_ERROR, json!({})),
        ok(json!({ "data": { "limit_remaining": 1.0 } })),
    )
    .await;
    let credits = OpenRouterCredits::at(key(), &api);

    assert_eq!(credits.get().await, unknown());
    // A failure waits as long as a reading before OpenRouter is asked again.
    assert_eq!(credits.get().await, unknown());
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    let (malformed, _) = openrouter(ok(json!({ "data": { "total": 1 } })), ok(json!({}))).await;
    assert_eq!(
        OpenRouterCredits::at(key(), &malformed).get().await,
        unknown()
    );

    assert_eq!(OpenRouterCredits::at(None, &api).get().await, unknown());
}

#[tokio::test]
async fn an_unreachable_openrouter_keeps_the_last_balance() {
    let (api, _) = openrouter(
        ok(json!({ "data": { "total_credits": 10, "total_usage": 4 } })),
        ok(json!({})),
    )
    .await;
    let credits = OpenRouterCredits::at(key(), &api);
    let first = credits.get().await;

    // The reading goes stale and OpenRouter is gone.
    let mut read = credits.read.lock().await;
    read.as_mut().unwrap().at = Instant::now().checked_sub(FRESH_FOR).unwrap();
    drop(read);
    let gone = OpenRouterCredits {
        api: "http://127.0.0.1:9".to_owned(),
        ..credits
    };

    assert_eq!(gone.get().await, first);
    assert_eq!(first.remaining, Some(6.0));
}
