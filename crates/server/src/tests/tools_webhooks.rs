use super::*;
use crate::{
    agent::models::ModelChoices,
    api::http::Local,
    app::{App, ServerTools},
    push::Pulse,
    store::TestDb,
};
use flashmind::{
    core::CancellationToken,
    types::{AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider},
};
use hmac::{Hmac, Mac};
use iroh::SecretKey;
use sha2::Sha256;

struct DummyLlm;

impl LlmProvider for DummyLlm {
    fn name(&self) -> &str {
        "test"
    }

    fn provider(&self) -> Provider {
        Provider::OpenAi
    }

    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        unreachable!("not called in webhook tests")
    }
}

async fn run(tool: &dyn Tool, call: &str, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new(call, args, None, &cancel))
        .await
        .expect("tool runs")
}

async fn test_app(key: &SecretKey) -> (TestDb, Arc<App>, Arc<User>) {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let app = App::new(
        store,
        Arc::new(DummyLlm),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools {
            server_id: Some(key.public()),
            ..Default::default()
        },
        ModelChoices::only("openai:test".parse().unwrap()),
    );
    let signed_in = app
        .sign_in(&SecretKey::generate().public())
        .await
        .unwrap()
        .expect("expected sign-in");
    (db, app, signed_in.user)
}

#[test]
fn validate_custom_domain_normalizes_valid_urls() {
    assert_eq!(
        validate_custom_domain("https://hooks.example.com/"),
        Ok("https://hooks.example.com".to_owned())
    );
    assert_eq!(
        validate_custom_domain("  http://localhost:8080///  "),
        Ok("http://localhost:8080".to_owned())
    );
}

#[test]
fn validate_custom_domain_rejects_invalid_urls() {
    assert!(validate_custom_domain("").is_err());
    assert!(validate_custom_domain("hooks.example.com").is_err());
    assert!(validate_custom_domain("ftp://hooks.example.com").is_err());
    assert!(validate_custom_domain("https://hooks.example.com?foo=bar").is_err());
    assert!(validate_custom_domain("https://hooks.example.com#frag").is_err());
}

#[tokio::test]
async fn webhook_tools_gate_on_approval_refuse_untrusted_and_crud() {
    let key = SecretKey::generate();
    let (_db, app, user) = test_app(&key).await;

    // Untrusted turn is refused even if approved.
    let untrusted = CreateWebhookTool {
        app: app.clone(),
        user: user.clone(),
        approved: Some("c0".into()),
        untrusted: true,
    };
    let denied = run(&untrusted, "c0", json!({"name": "Deploy"})).await;
    assert!(!denied.is_success());
    assert!(app.store.list_webhooks(user.id()).await.unwrap().is_empty());

    // Unapproved create interrupts with approval card omitting the secret value.
    let create_unapproved = CreateWebhookTool {
        app: app.clone(),
        user: user.clone(),
        approved: None,
        untrusted: false,
    };
    let interrupted = run(
        &create_unapproved,
        "c1",
        json!({
            "name": "Deploy",
            "custom_domain": "https://hooks.example.com/",
            "secret": "super-secret-value",
            "prompt": "Summarize deployment status"
        }),
    )
    .await;
    assert!(interrupted.is_interrupt());
    assert!(app.store.list_webhooks(user.id()).await.unwrap().is_empty());

    // Approved create persists and returns custom-domain URL.
    let create_approved = CreateWebhookTool {
        app: app.clone(),
        user: user.clone(),
        approved: Some("c2".into()),
        untrusted: false,
    };
    let created = run(
        &create_approved,
        "c2",
        json!({
            "name": "Deploy",
            "custom_domain": "https://hooks.example.com/",
            "secret": "super-secret-value",
            "prompt": "Summarize deployment status"
        }),
    )
    .await;
    assert!(created.is_success(), "{}", created.output());
    assert!(
        created
            .output()
            .contains("https://hooks.example.com/webhooks/")
    );

    let rows = app.store.list_webhooks(user.id()).await.unwrap();
    assert_eq!(rows.len(), 1);
    let wh_id = rows[0].id.clone();

    // List tool shows the webhook and server ID.
    let list = ListWebhooksTool {
        app: app.clone(),
        user: user.clone(),
    };
    let listed = run(&list, "c3", json!({})).await;
    assert!(listed.is_success());
    assert!(listed.output().contains("Deploy"));
    assert!(listed.output().contains(&key.public().to_string()));

    // Update disables the webhook when approved.
    let update = UpdateWebhookTool {
        app: app.clone(),
        user: user.clone(),
        approved: Some("c4".into()),
        untrusted: false,
    };
    let updated = run(&update, "c4", json!({"id": wh_id, "enabled": false})).await;
    assert!(updated.is_success(), "{}", updated.output());
    assert!(
        !app.store
            .get_webhook(user.id(), &rows[0].id)
            .await
            .unwrap()
            .unwrap()
            .enabled
    );

    // Delete removes the webhook when approved.
    let delete = DeleteWebhookTool {
        app: app.clone(),
        user: user.clone(),
        approved: Some("c5".into()),
        untrusted: false,
    };
    let deleted = run(&delete, "c5", json!({"id": rows[0].id})).await;
    assert!(deleted.is_success(), "{}", deleted.output());
    assert!(app.store.list_webhooks(user.id()).await.unwrap().is_empty());
}

#[tokio::test]
async fn public_url_verify_save_and_inbound_webhook_delivery() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let key = SecretKey::generate();
    let (_db, app, user) = test_app(&key).await;
    let local = Local::start(app.clone(), &key, Pulse::manual())
        .await
        .unwrap();

    // VerifyPublicUrlTool verifies GET <url>/server against our server ID.
    let verify = VerifyPublicUrlTool { app: app.clone() };
    let verified = run(&verify, "v1", json!({"url": local.url()})).await;
    assert!(
        verified.is_success(),
        "verify failed: {}",
        verified.output()
    );
    assert!(verified.output().contains("Verified:"));

    // SetPublicUrlTool asks approval first, then persists to DB and updates App.
    let set_unapproved = SetPublicUrlTool {
        app: app.clone(),
        user: user.clone(),
        approved: None,
        untrusted: false,
    };
    assert!(
        run(&set_unapproved, "s1", json!({"url": local.url()}))
            .await
            .is_interrupt()
    );
    assert!(app.public_url().is_none());

    let set_approved = SetPublicUrlTool {
        app: app.clone(),
        user: user.clone(),
        approved: Some("s2".into()),
        untrusted: false,
    };
    let saved = run(&set_approved, "s2", json!({"url": local.url()})).await;
    assert!(saved.is_success(), "{}", saved.output());
    assert_eq!(app.public_url().as_deref(), Some(local.url()));
    assert_eq!(
        app.store.public_url().await.unwrap().as_deref(),
        Some(local.url())
    );

    // Create a webhook with a secret and POST to it over HTTP.
    let row = app
        .store
        .create_webhook(
            user.id(),
            NewWebhook {
                name: "CI",
                secret: Some("whsec_live"),
                custom_domain: None,
                prompt: Some("Alert on failure"),
                chat_id: None,
                bot_id: None,
            },
        )
        .await
        .unwrap();

    let endpoint = format!("{}/webhooks/{}", local.url(), row.token);
    let client = reqwest::Client::new();
    let payload = br#"{"event":"build_failed","repo":"demo"}"#;

    // Missing secret -> 401.
    let bad = client
        .post(&endpoint)
        .body(payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Valid HMAC-SHA256 -> 202 Accepted.
    let mut mac = Hmac::<Sha256>::new_from_slice(b"whsec_live").unwrap();
    mac.update(payload);
    let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let ok = client
        .post(&endpoint)
        .header("x-hub-signature-256", sig)
        .body(payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::ACCEPTED);

    // Valid Composio-style Standard Webhooks signature (raw secret bytes) -> 202 Accepted.
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    let msg_id = "msg_composio_1";
    let ts = "1735000000";
    let mut std_mac = Hmac::<Sha256>::new_from_slice(b"whsec_live").unwrap();
    std_mac.update(msg_id.as_bytes());
    std_mac.update(b".");
    std_mac.update(ts.as_bytes());
    std_mac.update(b".");
    std_mac.update(payload);
    let std_sig = format!("v1,{}", BASE64.encode(std_mac.finalize().into_bytes()));
    let composio_ok = client
        .post(&endpoint)
        .header("webhook-id", msg_id)
        .header("webhook-timestamp", ts)
        .header("webhook-signature", std_sig)
        .body(payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(composio_ok.status(), reqwest::StatusCode::ACCEPTED);

    // Unknown token -> 404.
    let missing = client
        .post(format!("{}/webhooks/does-not-exist", local.url()))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);
}
