use super::*;
use crate::{
    agent::models::ModelChoices,
    app::{App, ServerTools},
    store::TestDb,
};
use async_trait::async_trait;
use axum::{
    Router,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::get,
};
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};

/// A provider nothing here calls.
struct Silent;

#[async_trait]
impl LlmProvider for Silent {
    fn name(&self) -> &str {
        "silent"
    }
    fn provider(&self) -> Provider {
        Provider::OpenAi
    }
    fn complete(&self, _: CompletionRequest) -> CompletionStream {
        unreachable!("a key completes nothing")
    }
}

/// Search on a Firecrawl that answers the check of the key `test-key` with `answer`.
async fn search(answer: StatusCode) -> SearchTool {
    let router = Router::new().route(
        "/v2/team/credit-usage",
        get(move |headers: HeaderMap| async move {
            assert_eq!(headers[AUTHORIZATION], "Bearer test-key");
            answer
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move { axum::serve(listener, router).await });

    SearchTool::at(format!("http://{address}/v2/search")).expect("a search tool")
}

/// The key `user`'s turns use, for search and for the page tools alike.
async fn used(app: &App, user: &User) -> Option<String> {
    let web = app.web_access(user).await;
    let key = web.key.map(|key| key.expose_secret().to_owned());
    let search = web
        .search
        .map(|search| search.key().expose_secret().to_owned());
    assert_eq!(search, key);
    key
}

#[tokio::test]
async fn a_users_own_key_is_used_before_the_servers_and_only_for_them() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let model = "openai:test"
        .parse::<flashmind::types::Model>()
        .expect("a model");
    let app = App::new(
        store.clone(),
        Arc::new(Silent),
        AgentLlmConfig::new(model.clone()),
        ServerTools {
            search: Some(Arc::new(
                SearchTool::new("server-key".into()).expect("a search tool"),
            )),
            firecrawl_key: Some("server-key".to_owned().into()),
            ..ServerTools::default()
        },
        ModelChoices::only(model),
    );
    let alice = User::for_test(store.clone(), "alice");
    let bob = User::for_test(store, "bob");
    assert_eq!(used(&app, &alice).await.as_deref(), Some("server-key"));

    alice
        .keep_firecrawl(search(StatusCode::OK).await)
        .await
        .expect("the key is saved");

    assert_eq!(used(&app, &alice).await.as_deref(), Some("test-key"));
    assert_eq!(used(&app, &bob).await.as_deref(), Some("server-key"));
    let shown = alice
        .firecrawl_integration(app.has_firecrawl_key())
        .await
        .expect("the status");
    assert!(shown.user_key && shown.server_key);
    assert_eq!(shown.last4.as_deref(), Some("-key"));

    // A restart reads the saved key again.
    *alice.user_firecrawl.lock().await = None;
    assert_eq!(used(&app, &alice).await.as_deref(), Some("test-key"));

    alice.set_firecrawl_key(None).await.expect("removed");

    assert_eq!(used(&app, &alice).await.as_deref(), Some("server-key"));
    *alice.user_firecrawl.lock().await = None;
    assert_eq!(used(&app, &alice).await.as_deref(), Some("server-key"));
}

#[tokio::test]
async fn a_key_firecrawl_does_not_accept_is_not_saved() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let alice = User::for_test(store, "alice");

    for (answer, said) in [
        (StatusCode::UNAUTHORIZED, "rejected"),
        (StatusCode::BAD_GATEWAY, "Could not check"),
    ] {
        let Err(ApiError::BadRequest { message }) =
            alice.keep_firecrawl(search(answer).await).await
        else {
            panic!("the key was taken after {answer}");
        };
        assert!(message.contains(said), "{message}");
    }

    for text in ["  ", "fc two words"] {
        assert!(alice.set_firecrawl_key(Some(text.into())).await.is_err());
    }

    assert!(alice.firecrawl().await.is_none());
    let shown = alice
        .firecrawl_integration(false)
        .await
        .expect("the status");
    assert!(!shown.user_key && shown.last4.is_none());
}
