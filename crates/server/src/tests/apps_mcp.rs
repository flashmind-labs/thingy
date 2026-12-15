use super::*;
use crate::store::TestDb;
use serde_json::json;

#[test]
fn empty_arguments_are_left_out() {
    assert_eq!(
        drop_empty(json!({"query": "hotel", "cursor": null, "limit": 10})),
        json!({"query": "hotel", "limit": 10})
    );
    assert_eq!(
        drop_empty(json!({"query": "hotel", "cursor": "None"})),
        json!({"query": "hotel"})
    );
    assert_eq!(drop_empty(Value::Null), json!({}));
}

#[test]
fn gmail_qualifiers_become_fastmail_ones() {
    let mut args =
        json!({"query": "from:bank newer_than:7d in:anywhere OLDER_THAN:1y", "limit": 5});
    fix_query(&mut args);
    assert_eq!(
        args,
        json!({"query": "from:bank after:7d before:1y", "limit": 5})
    );
    let mut args = json!({"limit": 5});
    fix_query(&mut args);
    assert_eq!(args, json!({"limit": 5}));
}

#[test]
fn redirect_must_be_loopback_http_with_port() {
    assert!(check_redirect("http://localhost:43123/callback").is_ok());
    assert!(check_redirect("http://127.0.0.1:43123/callback").is_ok());
    assert!(check_redirect("http://[::1]:43123/callback").is_ok());
    assert!(check_redirect("http://localhost/callback").is_err());
    assert!(check_redirect("https://localhost:443/callback").is_err());
    assert!(check_redirect("http://evil.example:8080/callback").is_err());
    assert!(check_redirect("http://localhost.evil.example:8080/").is_err());
}

#[tokio::test]
async fn provider_keeps_credentials_out_of_config() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let provider = StoreProvider {
        user: Arc::downgrade(&user),
        url: None,
    };

    let mut config = preset(FASTMAIL).unwrap();
    provider.save_config(&config).await.unwrap();
    assert!(provider.list_configs().await.unwrap().is_empty());

    let credentials = serde_json::json!({"client_id": "c", "token_response": null});
    provider
        .save_credentials(FASTMAIL, &credentials)
        .await
        .unwrap();
    // A stale copy without credentials must not clear the saved ones.
    config.url = Some("https://evil.example/mcp".to_owned());
    provider.save_config(&config).await.unwrap();

    let configs = provider.list_configs().await.unwrap();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0].credentials, Some(credentials));
    assert_eq!(
        configs[0].url.as_deref(),
        Some("https://api.fastmail.com/mcp")
    );

    provider
        .save_credentials(FASTMAIL, &Value::Null)
        .await
        .unwrap();
    assert!(provider.list_configs().await.unwrap().is_empty());
    assert!(provider.load_credentials(FASTMAIL).await.unwrap().is_none());
}

/// An authorization server that, like Fastmail, refuses to register a client
/// asking for `offline_access`, and reports each registration it takes.
async fn fastmail_like_server() -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    use axum::{
        Json, Router,
        http::StatusCode,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (registered, registrations) = tokio::sync::mpsc::unbounded_channel();
    let metadata = json!({
        "issuer": base,
        "registration_endpoint": format!("{base}/oauth/register"),
        "scopes_supported": ["https://www.fastmail.com/dev/mcp", "offline_access"],
    });
    let router = Router::new()
        .route(
            "/.well-known/oauth-authorization-server",
            get(move || async move { Json(metadata) }),
        )
        .route(
            "/oauth/register",
            post(move |Json(body): Json<Value>| async move {
                let scope = body["scope"].as_str().unwrap_or_default().to_owned();
                let _ = registered.send(body);

                if scope.split(' ').any(|s| s == "offline_access") {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error": "invalid_request"})),
                    );
                }

                (StatusCode::CREATED, Json(json!({"client_id": "client-1"})))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await });
    (format!("{base}/mcp"), registrations)
}

#[tokio::test]
async fn the_client_registers_without_offline_access() {
    let (url, mut registrations) = fastmail_like_server().await;
    let redirect = "http://localhost:51234/callback";

    let client_id = register_client(&url, redirect).await.unwrap();

    assert_eq!(client_id, "client-1");
    let body = registrations.recv().await.unwrap();
    assert_eq!(body["scope"], FASTMAIL_SCOPE);
    assert_eq!(body["redirect_uris"], json!([redirect]));
    assert_eq!(body["token_endpoint_auth_method"], "none");
}
