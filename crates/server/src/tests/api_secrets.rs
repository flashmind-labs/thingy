//! Settings > Secrets: the allows a card's Always saved, listed and taken
//! back by their owner only, and gone with their secret.

use super::*;
use crate::{
    account::user::User,
    agent::models::ModelChoices,
    app::{App, ServerTools},
    protocol::DeviceKind,
    store::TestDb,
};
use async_trait::async_trait;
use flashmind::types::{
    AgentLlmConfig, CompletionRequest, CompletionStream, LlmProvider, Provider,
};
use iroh::SecretKey;
use std::sync::Arc;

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

fn cx(app: &Arc<App>, user: &str) -> Cx {
    Cx {
        app: app.clone(),
        user: User::for_test(app.store.clone(), user),
        device: DeviceKind::Desktop {},
        primary: true,
        key: SecretKey::generate().public(),
        server: SecretKey::generate().public(),
        platform: None,
    }
}

async fn add(cx: &Cx) {
    add_secret(
        cx.clone(),
        AddSecret {
            name: "GITHUB_TOKEN".to_owned(),
            value: SecretText::new("fake-token-5f3a9c"),
            hosts: vec!["api.github.com".to_owned(), "*.github.com".to_owned()],
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn allows_are_listed_and_taken_back_by_their_owner_only() {
    let db = TestDb::new().await.unwrap();
    let app = App::new(
        db.store().await.unwrap(),
        Arc::new(NoModel),
        AgentLlmConfig::new("openai:test".parse().unwrap()),
        ServerTools::default(),
        ModelChoices::only("openai:test".parse().unwrap()),
    );
    let alice = cx(&app, "alice");
    let bob = cx(&app, "bob");
    add(&alice).await;
    add(&bob).await;
    let hosts = ["api.github.com".parse().unwrap()];
    alice
        .user
        .allow_secret("GITHUB_TOKEN", &hosts)
        .await
        .unwrap();

    let listed = list_secret_allows(alice.clone(), ListSecretAllows {})
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].name.as_str(), listed[0].host.as_str()),
        ("GITHUB_TOKEN", "api.github.com")
    );
    assert!(
        list_secret_allows(bob.clone(), ListSecretAllows {})
            .await
            .unwrap()
            .is_empty()
    );

    let forget = |name: &str| ForgetSecretAllow {
        name: name.to_owned(),
        host: "api.github.com".to_owned(),
    };
    assert_eq!(
        forget_secret_allow(bob.clone(), forget("GITHUB_TOKEN"))
            .await
            .unwrap_err(),
        ApiError::NotFound {}
    );
    forget_secret_allow(alice.clone(), forget(" GITHUB_TOKEN "))
        .await
        .unwrap();
    assert_eq!(
        forget_secret_allow(alice.clone(), forget("GITHUB_TOKEN"))
            .await
            .unwrap_err(),
        ApiError::NotFound {}
    );

    // Deleting the secret deletes its allows.
    alice
        .user
        .allow_secret("GITHUB_TOKEN", &hosts)
        .await
        .unwrap();
    delete_secret(
        alice.clone(),
        DeleteSecret {
            name: "GITHUB_TOKEN".to_owned(),
        },
    )
    .await
    .unwrap();
    assert!(
        list_secret_allows(alice, ListSecretAllows {})
            .await
            .unwrap()
            .is_empty()
    );
}
