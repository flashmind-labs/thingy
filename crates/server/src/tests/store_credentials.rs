use super::*;
use crate::{protocol::ApiProvider, store::test_db::TestDb};

async fn save(
    store: &Store,
    user: &UserKey,
    key: &CredentialKey,
    slot: &Slot,
    secret: &str,
) -> CredentialRow {
    let secret = SecretString::from(secret);
    store
        .save_credential(
            user,
            key,
            NewCredential {
                slot,
                secret: &secret,
                last4: "0000",
                account: None,
                to_machines: false,
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn credentials_belong_to_their_owner() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let bob = UserKey::for_test("bob");
    let key = CredentialKey::random();
    let forgejo = Slot::Forgejo("https://git.example.com".parse().unwrap());
    let first = save(&store, &alice, &key, &forgejo, "token-one").await;
    let second = save(
        &store,
        &alice,
        &key,
        &Slot::Forgejo("https://code.example.org".parse().unwrap()),
        "token-two",
    )
    .await;
    let api = Slot::ApiKey(ApiProvider::OpenAi);
    save(&store, &alice, &key, &api, "sk-kept-here").await;
    // Saving the same server again replaces it.
    let replaced = save(&store, &alice, &key, &forgejo, "token-three").await;
    assert_ne!(replaced.id, first.id);

    assert!(store.credentials(&bob, &key).await.unwrap().is_empty());
    assert!(!store.remove_credential(&bob, &second.id).await.unwrap());

    let listed = store.credentials(&alice, &key).await.unwrap();
    assert_eq!(listed.len(), 3);

    assert!(store.remove_credential(&alice, &second.id).await.unwrap());
    assert_eq!(store.credentials(&alice, &key).await.unwrap().len(), 2);

    // A row moved to another user, as by a write that skipped the
    // store, does not open for them.
    sqlx::query("UPDATE credentials SET user_id=$1 WHERE id=$2")
        .bind(bob.as_ref())
        .bind(&replaced.id)
        .execute(&store.pool)
        .await
        .unwrap();
    let moved = store.credentials(&bob, &key).await.unwrap();
    assert_eq!(moved.len(), 1);
    assert!(moved[0].unreadable);

    // A provider this server does not know, as a newer one saved it,
    // lists as unreadable without failing the rest.
    sqlx::query("UPDATE credentials SET provider='newai' WHERE user_id=$1 AND kind='api_key'")
        .bind(alice.as_ref())
        .execute(&store.pool)
        .await
        .unwrap();
    let listed = store.credentials(&alice, &key).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].kind,
        CredentialKind::ApiKey {
            provider: "newai".into()
        }
    );
    assert!(listed[0].unreadable);
}
