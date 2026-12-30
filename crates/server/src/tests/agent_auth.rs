use super::chatgpt::{self, Endpoints, SCOPES};
use crate::store::Seat;
use crate::{
    account::credentials::CredentialKey, agent::provider::MultiProvider,
    memory::memories::embeddings::Embedders, store::TestDb,
};
use axum::{
    Json, Router,
    extract::Form,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use flashmind::llm::responses::AccessTokenSource;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::net::TcpListener;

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
    chatgpt::save_auth(&store, &cred_key, &Seat::Admin, &auth, "owner")
        .await
        .expect("save auth");

    let tokens = Arc::new(chatgpt::ChatGptTokens::with_endpoints(
        Seat::Admin,
        auth.clone(),
        store.clone(),
        cred_key.clone(),
        endpoints.clone(),
    ));
    let (t1, t2) = tokio::join!(tokens.access_token(), tokens.access_token());
    assert_eq!(t1.unwrap().expose_secret(), "at-refreshed-1");
    assert_eq!(t2.unwrap().expose_secret(), "at-refreshed-1");
    assert_eq!(refresh_calls.load(Ordering::SeqCst), 1);

    let reloaded = chatgpt::load_auth(&store, &cred_key, &Seat::Admin)
        .await
        .expect("load")
        .expect("present");
    assert_eq!(reloaded.refresh_token.expose_secret(), "rt-rotated-1");

    // A refresh whose caller went away is kept, and the next expiry starts another one.
    let saved_after = async |calls: usize| {
        let wanted = format!("rt-rotated-{calls}");
        let saved = async || {
            let auth = chatgpt::load_auth(&store, &cred_key, &Seat::Admin).await;
            auth.expect("load").expect("present").refresh_token
        };

        while saved().await.expose_secret() != wanted {
            tokio::task::yield_now().await;
        }
    };
    tokens.expire();
    let left = tokio::time::timeout(Duration::from_millis(20), tokens.access_token()).await;
    assert!(left.is_err(), "the caller left during the refresh");
    saved_after(2).await;
    assert_eq!(
        tokens.access_token().await.unwrap().expose_secret(),
        "at-refreshed-2"
    );
    tokens.expire();
    assert_eq!(
        tokens.access_token().await.unwrap().expose_secret(),
        "at-refreshed-3"
    );

    // A member's refresh is saved as theirs, and the admin's sign-in stays as it was.
    let key = iroh::SecretKey::from_bytes(&[9u8; 32]).public();
    store.claim_instance_new(&key).await.expect("claimed");
    let invite = store.invite_member("Sam").await.expect("invited");
    let phone = crate::store::NewKey {
        endpoint: iroh::SecretKey::from_bytes(&[10u8; 32]).public(),
        name: "Phone",
        kind: Default::default(),
    };
    let sam = store
        .join_as_member(&invite.code, &phone)
        .await
        .expect("the store answers")
        .expect("joined");
    let seat = store.access().seat(&sam);
    let member = chatgpt::ChatGptTokens::with_endpoints(
        seat.clone(),
        auth,
        store.clone(),
        cred_key.clone(),
        endpoints,
    );
    member.access_token().await.expect("refreshed");
    let saved = async |seat: &Seat| {
        chatgpt::load_auth(&store, &cred_key, seat)
            .await
            .expect("load")
            .expect("present")
            .refresh_token
    };
    assert_eq!(saved(&seat).await.expose_secret(), "rt-rotated-4");
    assert_eq!(saved(&Seat::Admin).await.expose_secret(), "rt-rotated-3");

    // One saved for a person does not open for another.
    let sealed = store.chatgpt_auth_sealed(&seat).await.unwrap().unwrap();
    store
        .set_chatgpt_auth_sealed(&Seat::Admin, Some(&sealed), "test")
        .await
        .unwrap();
    assert!(
        chatgpt::load_auth(&store, &cred_key, &Seat::Admin)
            .await
            .is_err()
    );
    srv.abort();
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
        crate::app::ProviderAuthRuntime::with_openrouter_state(
            multi.clone(),
            false,
            crate::protocol::OpenRouterAuthSource::None,
            None,
            Default::default(),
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
