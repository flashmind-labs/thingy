//! What the database keeps of a share, which no request returns: the frozen
//! text, only a hash of the secret, who it is bound to and when it expires.

use super::*;
use crate::{
    agent::models::ModelChoices,
    api::peer,
    app::{App, ServerTools, Sharing, testing::NoModel},
    protocol::{AddressProblem, ShareAddress, ShareState, ShareTicket, SharedCopy, http},
    store::{TestDb, test_chat, test_turn},
};
use flashmind::types::AgentLlmConfig;
use iroh::SecretKey;
use std::sync::Arc;

fn address() -> Result<ShareAddress, AddressProblem> {
    Ok("https://chat.example.com".parse().expect("an address"))
}

#[tokio::test]
async fn a_share_keeps_the_previewed_text_and_only_a_hash_of_its_secret() {
    let db = TestDb::new().await.expect("a test database");
    let store = db.store().await.expect("a store");
    let tools = ServerTools {
        sharing: Sharing::On,
        ..ServerTools::default()
    };
    let app = App::new(
        store.clone(),
        Arc::new(NoModel),
        AgentLlmConfig::new("openai:test".parse().expect("a model name")),
        tools,
        ModelChoices::only("openai:test".parse().expect("a model name")),
    );
    let endpoint = peer::bind_local(SecretKey::generate(), 0).await;
    let _sharing = app.shares().start(endpoint.expect("an endpoint"));
    let account = store.account("alice").await.expect("the store");
    let user = app.user_for(&account.expect("alice has an account"));
    let key = UserKey::for_test("alice");
    let chat = test_chat("trip");
    test_turn(&store, &key, chat, "Where to?", 1000)
        .await
        .expect("a turn");

    let preview = app
        .shares()
        .preview(&user, chat, None)
        .await
        .expect("a preview");
    let friend = SecretKey::generate().public();
    let person = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO share_people (id, user_id, key, name) VALUES ($1, 'alice', $2, 'Ana')",
    )
    .bind(person)
    .bind(&friend.as_bytes()[..])
    .execute(&store.pool)
    .await
    .expect("a saved person");
    let made = app
        .shares()
        .make(&user, chat, Some(person), &preview.digest, address())
        .await
        .expect("a share");
    assert_eq!(made.state, ShareState::Bound);
    test_turn(&store, &key, chat, "And later?", 2000)
        .await
        .expect("a later turn");

    let (copy, hash, bound): (Vec<u8>, Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT copy, secret_hash, bound_key FROM chat_shares WHERE id = $1")
            .bind(made.id)
            .fetch_one(&store.pool)
            .await
            .expect("the share's row");
    assert_eq!(
        http::decode::<SharedCopy>(&copy).expect("a copy"),
        preview.copy
    );
    let url = made.url.expect("a link");
    let ticket: ShareTicket = url.expose().parse().expect("a share link");
    assert_eq!(hash, blake3::hash(&ticket.secret.0).as_bytes());
    assert_eq!(bound, friend.as_bytes());

    sqlx::query("UPDATE chat_shares SET expires_at = now() WHERE id = $1")
        .bind(made.id)
        .execute(&store.pool)
        .await
        .expect("the share expires");
    let listed = app.shares().list(&user).await.expect("the shares");
    assert_eq!(listed[0].state, ShareState::Expired);

    // Cancelling drops the text, and an expired share stays expired.
    let seen = app
        .shares()
        .preview(&user, chat, None)
        .await
        .expect("a preview");
    let open = app
        .shares()
        .make(&user, chat, None, &seen.digest, address())
        .await
        .expect("a share");

    for share in [made.id, open.id] {
        app.shares().cancel(&user, share).await.expect("cancelled");
    }

    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_shares WHERE copy IS NOT NULL")
        .fetch_one(&store.pool)
        .await
        .expect("the rows");
    assert_eq!(kept, 0);
    let listed = app.shares().list(&user).await.expect("the shares");
    let states: Vec<_> = listed.iter().map(|share| (share.id, share.state)).collect();
    assert_eq!(
        states,
        [
            (open.id, ShareState::Cancelled),
            (made.id, ShareState::Expired)
        ]
    );
}
