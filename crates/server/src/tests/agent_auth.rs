use super::{
    PendingFlow, PendingFlows, Pkce,
    chatgpt::{
        self, AUTHORIZE_URL, CALLBACK_PATH, DYNAMIC_CLIENT_ID, Endpoints, RESOURCE_URL, SCOPES,
    },
    loopback::{LoopbackServer, parse_callback_url},
    openrouter, validate_loopback_redirect,
};
use crate::{
    account::credentials::CredentialKey,
    agent::provider::{MultiProvider, parse_chatgpt_models},
    memory::memories::embeddings::Embedders,
    store::{Fact, Scope, TestDb},
};
use axum::{
    Json, Router,
    extract::Form,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use flashmind::llm::responses::AccessTokenSource;
use flashmind::types::{CompletionRequest, LlmProvider, Message, Provider};
use futures::StreamExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use url::Url;

#[test]
fn loopback_redirect_validation_requires_ipv4_port_and_exact_path() {
    assert!(
        validate_loopback_redirect("http://127.0.0.1:43210/auth/callback", "/auth/callback")
            .is_ok()
    );
    assert!(
        validate_loopback_redirect("http://localhost:43210/auth/callback", "/auth/callback")
            .is_err()
    );
    assert!(
        validate_loopback_redirect("https://127.0.0.1:43210/auth/callback", "/auth/callback")
            .is_err()
    );
    assert!(
        validate_loopback_redirect("http://127.0.0.1/auth/callback", "/auth/callback").is_err()
    );
    assert!(validate_loopback_redirect("http://127.0.0.1:43210/wrong", "/auth/callback").is_err());
    assert!(
        validate_loopback_redirect("http://127.0.0.1:43210/auth/callback?x=1", "/auth/callback")
            .is_err()
    );
}

#[test]
fn chatgpt_authorize_url_includes_dynamic_registration_or_reauth_params() {
    let pkce = Pkce::generate();
    let first = chatgpt::build_authorize_url(&chatgpt::AuthorizeParams {
        authorize_url: AUTHORIZE_URL,
        redirect_uri: "http://127.0.0.1:45123/auth/callback",
        host_id: "urn:uuid:11111111-1111-4111-8111-111111111111",
        pkce: &pkce,
        state: "state-1",
        nonce: "nonce-1",
        saved_client_id: None,
        id_token_hint: None,
        login_hint: None,
    })
    .expect("first authorize URL");
    let query: HashMap<String, String> = first.query_pairs().into_owned().collect();

    assert_eq!(
        query.get("client_id").map(String::as_str),
        Some(DYNAMIC_CLIENT_ID)
    );
    assert_eq!(
        query.get("agent_name_hint").map(String::as_str),
        Some("Thingy")
    );
    assert_eq!(
        query.get("resource").map(String::as_str),
        Some(RESOURCE_URL)
    );
    assert_eq!(query.get("scope").map(String::as_str), Some(SCOPES));
    assert_eq!(
        query.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(query.get("state").map(String::as_str), Some("state-1"));
    assert_eq!(query.get("nonce").map(String::as_str), Some("nonce-1"));

    let reauth = chatgpt::build_authorize_url(&chatgpt::AuthorizeParams {
        authorize_url: AUTHORIZE_URL,
        redirect_uri: "http://127.0.0.1:45123/auth/callback",
        host_id: "urn:uuid:11111111-1111-4111-8111-111111111111",
        pkce: &pkce,
        state: "state-2",
        nonce: "nonce-2",
        saved_client_id: Some("oaiapp_real123"),
        id_token_hint: Some("id.token.here"),
        login_hint: Some("person@example.com"),
    })
    .expect("reauth authorize URL");
    let reauth_q: HashMap<String, String> = reauth.query_pairs().into_owned().collect();

    assert_eq!(
        reauth_q.get("client_id").map(String::as_str),
        Some("oaiapp_real123")
    );
    assert!(!reauth_q.contains_key("agent_name_hint"));
    assert_eq!(
        reauth_q.get("id_token_hint").map(String::as_str),
        Some("id.token.here")
    );
    assert_eq!(
        reauth_q.get("login_hint").map(String::as_str),
        Some("person@example.com")
    );
}

#[test]
fn openrouter_authorize_url_supports_loopback_and_headless_modes() {
    let pkce = Pkce::generate();
    let local = openrouter::build_authorize_url(
        openrouter::AUTHORIZE_URL,
        Some("http://127.0.0.1:45123/auth/callback"),
        &pkce,
        Some("st-1"),
    )
    .expect("local OpenRouter URL");
    let q: HashMap<String, String> = local.query_pairs().into_owned().collect();

    assert_eq!(
        q.get("callback_url").map(String::as_str),
        Some("http://127.0.0.1:45123/auth/callback")
    );
    assert_eq!(
        q.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(q.get("key_label").map(String::as_str), Some("Thingy"));
    assert_eq!(q.get("state").map(String::as_str), Some("st-1"));

    let headless = openrouter::build_authorize_url(openrouter::AUTHORIZE_URL, None, &pkce, None)
        .expect("headless OpenRouter URL");
    let hq: HashMap<String, String> = headless.query_pairs().into_owned().collect();
    assert!(!hq.contains_key("callback_url"));
    assert_eq!(
        hq.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
}

#[test]
fn parse_chatgpt_models_filters_by_visibility_and_prefixes_openai() {
    let payload = json!({
        "models": [
            { "slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra", "visibility": "list", "context_window": 272000 },
            { "slug": "hidden-model", "display_name": "Hidden", "visibility": "hide" },
            { "slug": "gpt-6-1-terra", "visibility": "list" }
        ]
    });
    let models = parse_chatgpt_models(&payload).expect("parsed");

    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "openai:gpt-6.3-astra");
    assert_eq!(models[0].name.as_deref(), Some("ChatGPT: GPT 6.3 Astra"));
    assert_eq!(models[0].context_length, Some(272000));
    assert_eq!(models[1].id, "openai:gpt-6-1-terra");
    assert_eq!(models[1].name.as_deref(), Some("ChatGPT: GPT 6.1 Terra"));
    assert_eq!(models[1].context_length, None);
}

#[test]
fn callback_url_parser_validates_state_and_errors() {
    let ok = Url::parse("http://127.0.0.1:9999/auth/callback?code=abc&state=s1&client_id=oaiapp_1")
        .unwrap();
    let parsed = parse_callback_url(&ok, Some("s1")).expect("valid callback");
    assert_eq!(parsed.code, "abc");
    assert_eq!(parsed.client_id.as_deref(), Some("oaiapp_1"));

    assert!(parse_callback_url(&ok, Some("wrong")).is_err());

    let err = Url::parse(
        "http://127.0.0.1:9999/auth/callback?error=access_denied&error_description=cancelled",
    )
    .unwrap();
    assert!(parse_callback_url(&err, None).is_err());
}

#[test]
fn pending_flows_consume_once() {
    let flows = PendingFlows::default();
    flows.insert(
        "s1".to_owned(),
        PendingFlow::OpenRouter {
            created_at: Instant::now(),
            verifier: SecretString::from("verifier"),
        },
    );
    assert!(flows.take("s1").is_some());
    assert!(flows.take("s1").is_none());
}

#[tokio::test]
async fn openrouter_code_exchange_posts_pkce_verifier() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new().route(
        "/keys",
        post(|Json(body): Json<serde_json::Value>| async move {
            assert_eq!(body["code"], "or-code-123");
            assert_eq!(body["code_verifier"], "verifier-xyz");
            assert_eq!(body["code_challenge_method"], "S256");
            Json(json!({ "key": "sk-or-v1-test-key" }))
        }),
    );
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = thingy_proto::https::client().build().unwrap();
    let key = openrouter::exchange_code(
        &client,
        &format!("http://{addr}/keys"),
        "or-code-123",
        &SecretString::from("verifier-xyz"),
    )
    .await
    .expect("openrouter exchange");
    assert_eq!(key.expose_secret(), "sk-or-v1-test-key");
    server.abort();
}

#[tokio::test]
async fn loopback_server_receives_callback() {
    let server = LoopbackServer::bind(CALLBACK_PATH).await.unwrap();
    let redirect = server.redirect_uri().to_owned();
    let waiter = tokio::spawn(async move {
        server
            .wait_for_callback(Some("state-xyz"), Duration::from_secs(5))
            .await
    });

    let client = thingy_proto::https::client().build().unwrap();
    let resp = client
        .get(format!(
            "{redirect}?code=code-1&state=state-xyz&client_id=oaiapp_42"
        ))
        .send()
        .await
        .expect("hit loopback");
    assert!(resp.status().is_success());

    let params = waiter.await.unwrap().expect("callback parsed");
    assert_eq!(params.code, "code-1");
    assert_eq!(params.client_id.as_deref(), Some("oaiapp_42"));
}

#[tokio::test]
async fn chatgpt_token_exchange_jwks_and_serialized_refresh_persist_to_db() {
    let Ok(db) = TestDb::new().await else {
        return;
    };
    let store = db
        .store_with(Embedders::empty())
        .await
        .expect("store opens without embedders");
    let cred_key = Arc::new(CredentialKey::random());

    let (pem, der) = generate_test_rsa_key();
    let (n_b64, e_b64) = rsa_jwk_components(&der);

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let issuer = base.clone();

    let id_token = {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("test-kid".to_owned());
        let claims = json!({
            "iss": issuer,
            "aud": "oaiapp_test",
            "sub": "user-sub-1",
            "nonce": "nonce-99",
            "email": "tester@example.com",
            "exp": Utc::now().timestamp() + 3600,
            "https://api.openai.com/auth": {
                "chatgpt_plan_type": "plus",
                "chatgpt_account_id": "acct-1"
            }
        });
        encode(
            &header,
            &claims,
            &EncodingKey::from_rsa_pem(&pem).expect("rsa pem"),
        )
        .expect("sign jwt")
    };

    let refresh_calls = Arc::new(AtomicUsize::new(0));
    let refresh_calls_srv = refresh_calls.clone();
    let jwks_body = json!({
        "keys": [{
            "kty": "RSA",
            "kid": "test-kid",
            "use": "sig",
            "alg": "RS256",
            "n": n_b64,
            "e": e_b64
        }]
    });
    let app = Router::new()
        .route(
            "/jwks",
            get(move || {
                let body = jwks_body.clone();
                async move { Json(body) }
            }),
        )
        .route(
            "/token",
            post(move |Form(form): Form<HashMap<String, String>>| {
                let id_token = id_token.clone();
                let refresh_calls = refresh_calls_srv.clone();
                async move {
                    match form.get("grant_type").map(String::as_str) {
                        Some("authorization_code") => Json(json!({
                            "access_token": "at-initial",
                            "refresh_token": "rt-1",
                            "id_token": id_token,
                            "token_type": "Bearer",
                            "scope": SCOPES,
                            "expires_in": 3600
                        })),
                        Some("refresh_token") => {
                            let n = refresh_calls.fetch_add(1, Ordering::SeqCst) + 1;
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            Json(json!({
                                "access_token": format!("at-refreshed-{n}"),
                                "refresh_token": format!("rt-rotated-{n}"),
                                "token_type": "Bearer",
                                "expires_in": 3600
                            }))
                        }
                        other => panic!("unexpected grant_type: {other:?}"),
                    }
                }
            }),
        );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let endpoints = Endpoints {
        authorize: format!("{base}/authorize"),
        token: format!("{base}/token"),
        jwks: format!("{base}/jwks"),
        discovery: format!("{base}/discovery"),
        issuer: base.clone(),
    };
    let client = thingy_proto::https::client().build().unwrap();
    let mut auth = chatgpt::exchange_code(
        &client,
        &chatgpt::ExchangeParams {
            endpoints: &endpoints,
            client_id: "oaiapp_test",
            code: "code-1",
            verifier: &SecretString::from("verifier-1"),
            redirect_uri: "http://127.0.0.1:45123/auth/callback",
            expected_nonce: "nonce-99",
        },
    )
    .await
    .expect("chatgpt exchange");
    assert_eq!(auth.email.as_deref(), Some("tester@example.com"));
    assert_eq!(auth.plan_type.as_deref(), Some("plus"));

    // Force immediate expiry and verify two concurrent callers only trigger ONE refresh.
    auth.expires_at = Utc::now().timestamp() - 10;
    chatgpt::save_auth(&store, &cred_key, &auth, "owner")
        .await
        .expect("save auth");

    let tokens = Arc::new(chatgpt::ChatGptTokens::with_endpoints(
        auth,
        store.clone(),
        cred_key.clone(),
        endpoints,
    ));
    let (t1, t2) = tokio::join!(tokens.access_token(), tokens.access_token());
    assert_eq!(t1.unwrap().expose_secret(), "at-refreshed-1");
    assert_eq!(t2.unwrap().expose_secret(), "at-refreshed-1");
    assert_eq!(refresh_calls.load(Ordering::SeqCst), 1);

    let reloaded = chatgpt::load_auth(&store, &cred_key)
        .await
        .expect("load")
        .expect("present");
    assert_eq!(reloaded.refresh_token.expose_secret(), "rt-rotated-1");
    srv.abort();
}

#[tokio::test]
async fn zero_embedder_memory_store_falls_back_to_keywords_and_upgrades_live() {
    let Ok(db) = TestDb::new().await else {
        return;
    };
    let store = db
        .store_with(Embedders::empty())
        .await
        .expect("store opens with empty embedders");
    assert!(!store.has_embedders());

    let user = crate::account::user::UserKey::for_test("u-chatgpt-only");
    let id = store
        .add_memory(
            &user,
            Fact {
                content: "User keeps a sourdough starter named Bubbles in Berlin.",
                category: None,
                source: crate::protocol::MemorySource::User {},
                valid: None,
                origin: None,
                scope: Some(Scope::User),
                at: None,
                kind: None,
                refs: Vec::new(),
            },
        )
        .await
        .expect("add memory without embedders");

    let found = store
        .search_memories(&user, "sourdough Bubbles", None, None, 5)
        .await
        .expect("keyword fallback search");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].row.id, id);

    // Live-enable word embedders and verify missing vectors get healed cleanly.
    let embedders =
        crate::store::WordEmbedder::embedders(&crate::store::WORDS, &[&crate::store::WORDS]);
    store
        .set_embedders(embedders)
        .await
        .expect("hot-swap embedders");
    assert!(store.has_embedders());
    let healed = store.heal_vectors(&user, 16).await.expect("heal vectors");
    assert_eq!(healed, 1);

    // Verify MultiProvider reports unconfigured state cleanly when empty.
    let multi = MultiProvider::default();
    assert!(!multi.has_chatgpt());
    assert!(!multi.has_openrouter());
    assert_eq!(multi.provider(), Provider::OpenAi);
    assert!(multi.list_models().await.is_none());
}

#[tokio::test]
async fn app_provider_auth_enforces_owner_and_hot_swaps_openrouter() {
    let Ok(db) = TestDb::new().await else {
        return;
    };
    let store = db
        .store_with(Embedders::empty())
        .await
        .expect("store opens without embedders");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let app_http = Router::new().route(
        "/keys",
        post(|Json(body): Json<serde_json::Value>| async move {
            assert_eq!(body["code"], "or-code-live");
            Json(json!({ "key": "sk-or-v1-live-oauth" }))
        }),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app_http).await;
    });

    let multi = Arc::new(MultiProvider::default());
    let runtime = Arc::new(
        crate::app::ProviderAuthRuntime::new(
            multi.clone(),
            false,
            Default::default(),
            None,
            crate::memory::memories::embeddings::EmbedderConfig::default(),
            None,
        )
        .with_test_endpoints(
            Endpoints::default(),
            format!("{base}/auth"),
            format!("{base}/keys"),
        ),
    );
    let owner_key = iroh::SecretKey::from_bytes(&[7u8; 32]).public();
    store
        .claim_instance("owner-1", &owner_key)
        .await
        .expect("claim owner");
    let llm =
        flashmind::types::AgentLlmConfig::new("openrouter:openai/gpt-6.3-astra".parse().unwrap());
    let app = crate::app::App::new(
        store.clone(),
        multi.clone(),
        llm.clone(),
        crate::app::ServerTools {
            provider_auth: Some(runtime),
            ..Default::default()
        },
        crate::agent::models::ModelChoices::resolve(multi.as_ref(), llm.model, Vec::new()).await,
    );

    let owner = crate::account::user::User::for_test(store.clone(), "owner-1");
    let guest = crate::account::user::User::for_test(store.clone(), "guest-2");

    let initial = app.provider_auth_status(&owner).await.expect("status");
    assert!(initial.can_change);
    assert!(initial.needs_setup);
    assert!(!initial.chatgpt_connected);
    assert!(!initial.openrouter_connected);
    assert!(!initial.embeddings_enabled);
    assert!(app.decision().is_none());

    // Non-owner cannot start, finish, or disconnect provider auth.
    assert!(matches!(
        app.start_provider_auth(
            &guest,
            crate::protocol::ModelProviderAuth::OpenRouter,
            "http://127.0.0.1:45123/auth/callback"
        )
        .await,
        Err(crate::protocol::ApiError::Unauthorized {})
    ));
    assert!(matches!(
        app.disconnect_provider_auth(&guest, crate::protocol::ModelProviderAuth::OpenRouter)
            .await,
        Err(crate::protocol::ApiError::Unauthorized {})
    ));

    // Owner connects OpenRouter live via OAuth.
    let started = app
        .start_provider_auth(
            &owner,
            crate::protocol::ModelProviderAuth::OpenRouter,
            "http://127.0.0.1:45123/auth/callback",
        )
        .await
        .expect("start openrouter");
    let connected = app
        .finish_provider_auth(
            &owner,
            crate::protocol::ModelProviderAuth::OpenRouter,
            "or-code-live",
            &started.state,
            None,
        )
        .await
        .expect("finish openrouter");
    assert!(!connected.needs_setup);
    assert!(connected.openrouter_connected);
    assert_eq!(
        connected.openrouter_source,
        crate::protocol::OpenRouterAuthSource::Oauth
    );
    assert!(connected.embeddings_enabled);
    assert!(multi.has_openrouter());
    assert!(app.decision().is_some());

    // Owner disconnects OpenRouter live.
    let disconnected = app
        .disconnect_provider_auth(&owner, crate::protocol::ModelProviderAuth::OpenRouter)
        .await
        .expect("disconnect openrouter");
    assert!(disconnected.needs_setup);
    assert!(!disconnected.openrouter_connected);
    assert!(!disconnected.embeddings_enabled);
    assert!(!multi.has_openrouter());
    assert!(app.decision().is_none());
    srv.abort();
}

#[tokio::test]
async fn openrouter_config_can_disconnect_and_reauth_via_oauth_and_server_keys_override_config() {
    let Ok(db) = TestDb::new().await else {
        return;
    };
    let store = db
        .store_with(Embedders::empty())
        .await
        .expect("store opens without embedders");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let app_http = Router::new().route(
        "/keys",
        post(|Json(body): Json<serde_json::Value>| async move {
            assert_eq!(body["code"], "or-code-override");
            Json(json!({ "key": "sk-or-v1-oauth-override" }))
        }),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app_http).await;
    });

    let multi = Arc::new(MultiProvider::default());
    let cfg_provider: Arc<dyn LlmProvider> = Arc::new(
        flashmind::llm::openrouter::OpenRouterProvider::new("sk-or-config".to_owned()),
    );
    multi.set_openrouter(Some(cfg_provider));

    let runtime = Arc::new(
        crate::app::ProviderAuthRuntime::with_openrouter_state(
            multi.clone(),
            true,
            crate::protocol::OpenRouterAuthSource::Config,
            Some(SecretString::from("sk-or-config")),
            Default::default(),
            None,
            crate::memory::memories::embeddings::EmbedderConfig::default(),
            None,
        )
        .with_test_endpoints(
            Endpoints::default(),
            format!("{base}/auth"),
            format!("{base}/keys"),
        ),
    );
    let owner_key = iroh::SecretKey::from_bytes(&[9u8; 32]).public();
    store
        .claim_instance("owner-cfg", &owner_key)
        .await
        .expect("claim owner");
    let llm =
        flashmind::types::AgentLlmConfig::new("openrouter:openai/gpt-6.3-astra".parse().unwrap());
    let server_keys = Arc::new(crate::app::ServerKeysRuntime::from_config(
        &crate::app::ConfigServiceKeys {
            firecrawl: Some(SecretString::from("fc-from-config")),
            elevenlabs: None,
            mistral: None,
            openai: None,
            google: None,
        },
    ));
    let app = crate::app::App::new(
        store.clone(),
        multi.clone(),
        llm.clone(),
        crate::app::ServerTools {
            provider_auth: Some(runtime),
            server_keys: Some(server_keys),
            firecrawl_key: Some(SecretString::from("fc-from-config")),
            ..Default::default()
        },
        crate::agent::models::ModelChoices::resolve(multi.as_ref(), llm.model, Vec::new()).await,
    );

    let owner = crate::account::user::User::for_test(store.clone(), "owner-cfg");
    let guest = crate::account::user::User::for_test(store.clone(), "guest-cfg");

    // OpenRouter starts connected from config.toml and can now be disconnected by owner.
    let status = app.provider_auth_status(&owner).await.expect("status");
    assert!(status.openrouter_connected);
    assert_eq!(
        status.openrouter_source,
        crate::protocol::OpenRouterAuthSource::Config
    );

    let disconnected = app
        .disconnect_provider_auth(&owner, crate::protocol::ModelProviderAuth::OpenRouter)
        .await
        .expect("disconnect config openrouter");
    assert!(!disconnected.openrouter_connected);
    assert_eq!(
        disconnected.openrouter_source,
        crate::protocol::OpenRouterAuthSource::None
    );
    assert!(store.openrouter_config_disabled().await.expect("flag"));
    assert!(!multi.has_openrouter());

    // Owner re-authenticates OpenRouter via OAuth; server holds the new key and clears the disabled flag.
    let started = app
        .start_provider_auth(
            &owner,
            crate::protocol::ModelProviderAuth::OpenRouter,
            "http://127.0.0.1:45123/auth/callback",
        )
        .await
        .expect("start");
    let reconnected = app
        .finish_provider_auth(
            &owner,
            crate::protocol::ModelProviderAuth::OpenRouter,
            "or-code-override",
            &started.state,
            None,
        )
        .await
        .expect("finish");
    assert!(reconnected.openrouter_connected);
    assert_eq!(
        reconnected.openrouter_source,
        crate::protocol::OpenRouterAuthSource::Oauth
    );
    assert!(!store.openrouter_config_disabled().await.expect("flag"));
    assert!(multi.has_openrouter());

    // Server keys: non-owner cannot mutate.
    assert!(matches!(
        app.set_server_key(
            &guest,
            crate::protocol::ServerServiceKey::Firecrawl,
            Some(SecretString::from("fc-guest"))
        )
        .await,
        Err(crate::protocol::ApiError::Unauthorized {})
    ));

    // Firecrawl starts from config.toml, owner replaces it, then disconnects it (persisting override).
    let keys0 = app.server_keys_status(&owner).await.expect("keys0");
    assert!(keys0.can_change);
    let fc0 = keys0
        .keys
        .iter()
        .find(|k| k.service == crate::protocol::ServerServiceKey::Firecrawl)
        .expect("firecrawl status");
    assert!(fc0.configured);
    assert_eq!(fc0.source, crate::protocol::ServerKeySource::Config);

    let keys1 = app
        .set_server_key(
            &owner,
            crate::protocol::ServerServiceKey::Firecrawl,
            Some(SecretString::from("fc-saved")),
        )
        .await
        .expect("save firecrawl");
    let fc1 = keys1
        .keys
        .iter()
        .find(|k| k.service == crate::protocol::ServerServiceKey::Firecrawl)
        .expect("firecrawl saved");
    assert!(fc1.configured);
    assert_eq!(fc1.source, crate::protocol::ServerKeySource::Saved);
    assert!(
        store
            .server_key_sealed(crate::protocol::ServerServiceKey::Firecrawl)
            .await
            .expect("sealed")
            .is_some()
    );

    let keys2 = app
        .set_server_key(&owner, crate::protocol::ServerServiceKey::Firecrawl, None)
        .await
        .expect("disconnect firecrawl");
    let fc2 = keys2
        .keys
        .iter()
        .find(|k| k.service == crate::protocol::ServerServiceKey::Firecrawl)
        .expect("firecrawl cleared");
    assert!(!fc2.configured);
    assert_eq!(fc2.source, crate::protocol::ServerKeySource::None);
    assert!(
        store
            .server_key_config_disabled(crate::protocol::ServerServiceKey::Firecrawl)
            .await
            .expect("disabled")
    );

    // ElevenLabs key can be added live and cleared cleanly.
    let keys3 = app
        .set_server_key(
            &owner,
            crate::protocol::ServerServiceKey::ElevenLabs,
            Some(SecretString::from("xi-live-key")),
        )
        .await
        .expect("save elevenlabs");
    let el3 = keys3
        .keys
        .iter()
        .find(|k| k.service == crate::protocol::ServerServiceKey::ElevenLabs)
        .expect("elevenlabs saved");
    assert!(el3.configured);
    assert_eq!(el3.source, crate::protocol::ServerKeySource::Saved);

    srv.abort();
}

/// Generates an ephemeral 2048-bit RSA keypair via `openssl` for RS256 JWKS tests.
fn generate_test_rsa_key() -> (Vec<u8>, Vec<u8>) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let pem = Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .output()
        .expect("openssl genpkey")
        .stdout;
    let mut pub_cmd = Command::new("openssl")
        .args(["pkey", "-pubout", "-outform", "DER"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("openssl pkey");
    pub_cmd
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&pem)
        .expect("write pem");
    let der = pub_cmd.wait_with_output().expect("openssl output").stdout;
    (pem, der)
}

/// Extracts base64url RSA modulus `n` and exponent `e` from SubjectPublicKeyInfo DER.
fn rsa_jwk_components(spki_der: &[u8]) -> (String, String) {
    // Skip outer SEQUENCE, AlgorithmIdentifier SEQUENCE, and BIT STRING header to reach RSAPublicKey SEQUENCE.
    fn read_len(data: &[u8], pos: &mut usize) -> usize {
        let first = data[*pos];
        *pos += 1;
        if first & 0x80 == 0 {
            first as usize
        } else {
            let count = (first & 0x7f) as usize;
            let mut len = 0usize;
            for _ in 0..count {
                len = (len << 8) | data[*pos] as usize;
                *pos += 1;
            }
            len
        }
    }
    let mut pos = 0;
    assert_eq!(spki_der[pos], 0x30);
    pos += 1;
    let _ = read_len(spki_der, &mut pos);
    // AlgorithmIdentifier SEQUENCE
    assert_eq!(spki_der[pos], 0x30);
    pos += 1;
    let alg_len = read_len(spki_der, &mut pos);
    pos += alg_len;
    // BIT STRING
    assert_eq!(spki_der[pos], 0x03);
    pos += 1;
    let _ = read_len(spki_der, &mut pos);
    assert_eq!(spki_der[pos], 0x00); // unused bits
    pos += 1;
    // RSAPublicKey SEQUENCE
    assert_eq!(spki_der[pos], 0x30);
    pos += 1;
    let _ = read_len(spki_der, &mut pos);
    // INTEGER n
    assert_eq!(spki_der[pos], 0x02);
    pos += 1;
    let n_len = read_len(spki_der, &mut pos);
    let mut n = &spki_der[pos..pos + n_len];
    pos += n_len;
    while n.len() > 1 && n[0] == 0 {
        n = &n[1..];
    }
    // INTEGER e
    assert_eq!(spki_der[pos], 0x02);
    pos += 1;
    let e_len = read_len(spki_der, &mut pos);
    let mut e = &spki_der[pos..pos + e_len];
    while e.len() > 1 && e[0] == 0 {
        e = &e[1..];
    }
    (URL_SAFE_NO_PAD.encode(n), URL_SAFE_NO_PAD.encode(e))
}

#[tokio::test]
async fn a_google_key_serves_decisions_and_embeddings_and_openrouter_can_be_kept_off_chat() {
    let Ok(db) = TestDb::new().await else {
        return;
    };
    let store = db
        .store_with(Embedders::empty())
        .await
        .expect("store opens without embedders");
    let multi = Arc::new(MultiProvider::default());
    let runtime = Arc::new(crate::app::ProviderAuthRuntime::new(
        multi.clone(),
        false,
        Default::default(),
        None,
        crate::memory::memories::embeddings::EmbedderConfig::default(),
        None,
    ));
    let owner_key = iroh::SecretKey::from_bytes(&[11u8; 32]).public();
    store
        .claim_instance("owner-google", &owner_key)
        .await
        .expect("claim owner");
    let llm =
        flashmind::types::AgentLlmConfig::new("openrouter:openai/gpt-6.3-astra".parse().unwrap());
    let app = crate::app::App::new(
        store.clone(),
        multi.clone(),
        llm.clone(),
        crate::app::ServerTools {
            provider_auth: Some(runtime),
            ..Default::default()
        },
        crate::agent::models::ModelChoices::resolve(multi.as_ref(), llm.model, Vec::new()).await,
    );
    let owner = crate::account::user::User::for_test(store.clone(), "owner-google");
    let guest = crate::account::user::User::for_test(store.clone(), "guest-google");

    // The key alone turns on decisions and embeddings, and no chat model.
    let google = crate::protocol::ServerServiceKey::Google;
    app.set_server_key(&owner, google, Some(SecretString::from("google-key")))
        .await
        .expect("save the Google key");
    let decision = app.decision().expect("decisions on Google");
    assert_eq!(decision.model().to_string(), "google:gemini-decision-2");
    assert!(store.has_embedders());
    assert!(!multi.has_openrouter() && !multi.has_chatgpt());
    let choices = app.owner_model_choices().await;
    assert!(choices.models.is_empty());
    assert_eq!(choices.decision_models[0].id, "google:gemini-decision-2");

    // Only a connected provider's decision model can be picked.
    let decisions = crate::protocol::ModelUse::Decisions;
    app.set_owner_model(&owner, decisions, Some("google:gemini-decision-2"))
        .await
        .expect("pick Google's");
    assert!(
        app.set_owner_model(&owner, decisions, Some("google/gemini-decision-2"))
            .await
            .is_err()
    );

    // OpenRouter stays on for chat until ChatGPT can answer in its place.
    multi.set_openrouter(Some(Arc::new(
        flashmind::llm::openrouter::OpenRouterProvider::new("sk-or".to_owned()),
    )));
    assert!(matches!(
        app.set_openrouter_chat(&guest, false).await,
        Err(crate::protocol::ApiError::Unauthorized {})
    ));
    assert!(app.set_openrouter_chat(&owner, false).await.is_err());
    assert!(multi.chats_on_openrouter() && store.openrouter_chat().await.unwrap());

    store
        .set_openrouter_chat(false, "owner-google")
        .await
        .expect("save the switch");
    assert!(!store.openrouter_chat().await.unwrap());
    multi.set_openrouter_chat(false);
    assert!(multi.has_openrouter() && !multi.chats_on_openrouter());
    let status = app.provider_auth_status(&owner).await.expect("status");
    assert!(status.openrouter_connected);
    assert_eq!(status.openrouter_chat, Some(false));
    let refused = multi
        .complete(CompletionRequest::new(
            "openrouter:openai/gpt-6.3-astra".parse().unwrap(),
            vec![Message::user("hi")],
        ))
        .next()
        .await
        .expect("an answer")
        .expect_err("chat stays off OpenRouter");
    assert!(refused.to_string().contains("turned off for chat"));

    let status = app
        .set_openrouter_chat(&owner, true)
        .await
        .expect("allow it again");
    assert_eq!(status.openrouter_chat, Some(true));
    assert!(store.openrouter_chat().await.unwrap());

    // Without the key, both stop.
    app.set_server_key(&owner, google, None)
        .await
        .expect("remove the Google key");
    assert!(app.decision().is_none());
    assert!(!store.has_embedders());
}
