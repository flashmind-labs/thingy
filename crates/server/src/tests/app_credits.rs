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

    // A second window asking at once gets the same reading without asking again.
    assert_eq!(credits.get().await, read);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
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
    assert_eq!(asked.load(Ordering::SeqCst), 2);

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

#[tokio::test]
async fn the_key_says_what_it_spent_today_this_week_and_this_month() {
    let key_info = json!({ "data": {
        "limit": null, "limit_remaining": null, "usage": 30.5,
        "usage_daily": 0.42, "usage_weekly": 3.1, "usage_monthly": 12.25
    } });
    let (api, _) = openrouter(
        ok(json!({ "data": { "total_credits": 100, "total_usage": 75.5 } })),
        ok(key_info.clone()),
    )
    .await;

    let known = OpenRouterCredits::at(key(), &api).known().await;
    assert_eq!(known.credits.remaining, Some(24.5));
    assert_eq!(
        known.spend,
        AccountSpend {
            today: Some(0.42),
            week: Some(3.1),
            month: Some(12.25),
            // The account's usage when the key can read it.
            total: Some(75.5),
        }
    );

    // A key that may not read the account counts its own usage as the total.
    let (api, _) = openrouter((StatusCode::FORBIDDEN, json!({})), ok(key_info)).await;
    let known = OpenRouterCredits::at(key(), &api).known().await;
    assert_eq!(known.spend.total, Some(30.5));
    assert_eq!(known.spend.today, Some(0.42));

    // An older OpenRouter without the windows still gives the balance.
    let (api, _) = openrouter(
        ok(json!({ "data": { "total_credits": 10, "total_usage": 4 } })),
        ok(json!({ "data": { "limit": null, "limit_remaining": null, "usage": 4 } })),
    )
    .await;
    let known = OpenRouterCredits::at(key(), &api).known().await;
    assert_eq!(known.credits.remaining, Some(6.0));
    assert_eq!((known.spend.today, known.spend.total), (None, Some(4.0)));
}

#[tokio::test]
async fn elevenlabs_credits_reads_caches_and_hot_swaps_key() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let asked = Arc::new(AtomicUsize::new(0));
    let asked_srv = asked.clone();
    let app = Router::new().route(
        "/v1/user/subscription",
        get(move |headers: axum::http::HeaderMap| {
            let asked = asked_srv.clone();
            async move {
                asked.fetch_add(1, Ordering::SeqCst);
                let key = headers
                    .get("xi-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                if key == "xi-good" {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "tier": "creator",
                            "character_count": 66300,
                            "character_limit": 100000,
                            "next_character_count_reset_unix": 1_800_000_000
                        })),
                    )
                } else {
                    (StatusCode::UNAUTHORIZED, Json(json!({})))
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let reader = ElevenLabsCreditsReader::at(None, &format!("http://{addr}"));
    assert_eq!(reader.get().await, None);
    assert_eq!(asked.load(Ordering::SeqCst), 0);

    reader.set_key(Some(SecretString::from("xi-good"))).await;
    let first = reader.get().await.expect("elevenlabs credits");
    assert_eq!(first.used, 66300);
    assert_eq!(first.limit, 100000);
    assert_eq!(first.resets_at, Some(1_800_000_000));
    assert_eq!(first.tier.as_deref(), Some("creator"));
    assert_eq!(reader.get().await, Some(first));
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // Replacing with an unauthorized key invalidates cache and returns None.
    reader.set_key(Some(SecretString::from("xi-bad"))).await;
    assert_eq!(reader.get().await, None);
    assert_eq!(asked.load(Ordering::SeqCst), 2);

    // Clearing the key returns None without calling the API.
    reader.set_key(None).await;
    assert_eq!(reader.get().await, None);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    srv.abort();
}

mod details {
    use super::*;
    use crate::{
        agent::{
            metering::{CallUsage, Charge},
            models::ModelChoices,
        },
        app::ServerTools,
        store::{CreateRun, TestDb, test_chat},
    };
    use async_trait::async_trait;
    use flashmind::types::{
        AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider, TokenUsage,
    };
    use iroh::SecretKey;

    struct NoModel;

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

    fn call(prompt: u32, completion: u32, cost: f64, charge: &Charge) -> CallUsage {
        CallUsage {
            model: "openai:test".to_owned(),
            tokens: TokenUsage {
                prompt_tokens: prompt,
                completion_tokens: completion,
                total_tokens: prompt + completion,
                ..Default::default()
            },
            cost,
            charge: Some(charge.clone()),
            job: None,
            agent: None,
        }
    }

    #[tokio::test]
    async fn the_request_answers_the_callers_chat_and_never_anothers() {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let model = "openai:test".parse().expect("a model name");
        let app = App::new(
            store.clone(),
            Arc::new(NoModel),
            AgentLlmConfig::new("openai:test".parse().expect("a model name")),
            ServerTools::default(),
            ModelChoices::only(model),
        );
        let alice = app
            .sign_in(&SecretKey::generate().public())
            .await
            .expect("signing in")
            .expect("admitted")
            .user;
        let bob = crate::account::user::User::for_test(store.clone(), "bob");
        let chat = test_chat("usage-request");
        let CreateRun::Created(run) = alice.create_run(chat, "req-1", "hi").await.unwrap() else {
            panic!("the run was not created");
        };
        let turn = Charge::turn(chat, &run.id);
        let upkeep = Charge::background(chat);
        for (charge, call) in [
            (&turn, call(1200, 80, 0.003, &turn)),
            (&turn, call(1500, 20, 0.002, &turn)),
            (&upkeep, call(5000, 400, 0.001, &upkeep)),
        ] {
            store
                .add_chat_usage(alice.id(), charge, &call)
                .await
                .unwrap();
        }

        let details = app.usage_details(&alice, Some(chat)).await.unwrap();
        let chat_totals = details.chat.expect("the chat's turns");
        assert_eq!(
            (
                chat_totals.calls,
                chat_totals.input_tokens,
                chat_totals.output_tokens
            ),
            (2, 2700, 100)
        );
        assert!((chat_totals.cost - 0.005).abs() < 1e-9);
        assert_eq!(details.last_reply, Some(chat_totals));
        assert_eq!(details.background.map(|b| b.calls), Some(1));
        // No OpenRouter key on this server: no account spend.
        assert_eq!(details.account.total, None);

        // Bob does not own the chat, and no chat asks only for the account.
        for (user, session) in [(&bob, Some(chat)), (&alice, None)] {
            let details = app.usage_details(user, session).await.unwrap();
            assert_eq!(
                (details.chat, details.background, details.last_reply),
                (None, None, None)
            );
        }

        assert_eq!(app.credits(&alice).await.google_usage_url, None);
        app.set_server_key(
            &alice,
            ServerServiceKey::Google,
            Some(SecretString::from("AIza-test-key")),
        )
        .await
        .expect("set google key");
        assert_eq!(
            app.credits(&alice).await.google_usage_url.as_deref(),
            Some(GOOGLE_USAGE_URL)
        );
        app.set_server_key(&alice, ServerServiceKey::Google, None)
            .await
            .expect("clear google key");
        assert_eq!(app.credits(&alice).await.google_usage_url, None);
    }
}
