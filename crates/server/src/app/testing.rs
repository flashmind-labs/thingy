//! A test app with a database and iroh, and a fake Mac linked to it.

use crate::{
    account::user::User,
    agent::models::ModelChoices,
    api::peer,
    app::{App, ServerTools},
    protocol::desktop::DESKTOP_ALPN,
    store::TestDb,
};
use flashmind::types::{AgentLlmConfig, LlmProvider};
use iroh::{SecretKey, endpoint::Connection, protocol::Router};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

pub(crate) const WAIT: Duration = Duration::from_secs(30);

pub(crate) struct Linked {
    pub _db: TestDb,
    pub app: Arc<App>,
    pub router: Router,
}

/// An app on `model` with `tools`, serving iroh on this machine.
pub(crate) async fn linked(model: Arc<dyn LlmProvider>, tools: ServerTools) -> Linked {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let app = App::new(
        store,
        model,
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        tools,
        ModelChoices::only("openai:test".parse().expect("a model name")),
    );
    let endpoint = peer::bind_local(SecretKey::generate(), 0)
        .await
        .expect("the server's endpoint binds");
    let router = peer::serve(endpoint, axum::Router::new(), app.clone());
    Linked {
        _db: db,
        app,
        router,
    }
}

pub(crate) async fn dial_mac(linked: &Linked) -> (Arc<User>, iroh::Endpoint, Connection) {
    dial_mac_as(linked, SecretKey::generate()).await
}

/// `dial_mac`, with the Mac's own `key`.
pub(crate) async fn dial_mac_as(
    linked: &Linked,
    key: SecretKey,
) -> (Arc<User>, iroh::Endpoint, Connection) {
    let user = linked
        .app
        .sign_in(&key.public())
        .await
        .expect("signing in")
        .expect("a new key is never revoked")
        .user;
    let endpoint = peer::bind_local(key, 0).await.expect("the Mac binds");
    let connection = endpoint
        .connect(linked.router.endpoint().addr(), DESKTOP_ALPN)
        .await
        .expect("the Mac dials");
    timeout(WAIT, async {
        while linked.app.mac_of(user.id()).is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the Mac links");
    (user, endpoint, connection)
}
