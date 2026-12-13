use super::*;
use crate::store::test_db::TestDb;
use secrecy::ExposeSecret;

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
async fn a_secret_is_sealed_in_its_row_and_opens_back() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let key = CredentialKey::random();
    let slot = Slot::ApiKey(ApiProvider::OpenAi);
    let saved = save(&store, &alice, &key, &slot, "sk-plaintextvalue9f3c").await;

    let sealed: Vec<u8> = sqlx::query_scalar("SELECT secret FROM credentials WHERE id=$1")
        .bind(&saved.id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert!(
        !sealed
            .windows(b"plaintext".len())
            .any(|w| w == b"plaintext")
    );
    let opened = store.api_keys(&alice, &key).await.unwrap();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].secret.expose_secret(), "sk-plaintextvalue9f3c");
    assert!(!store.credentials(&alice, &key).await.unwrap()[0].unreadable);
    // Another key opens nothing; the row is skipped, not an error, and
    // listed as unreadable.
    let other = CredentialKey::random();
    assert!(store.credentials(&alice, &other).await.unwrap()[0].unreadable);
    assert!(store.api_keys(&alice, &other).await.unwrap().is_empty());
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
    assert!(store.api_keys(&bob, &key).await.unwrap().is_empty());

    let listed = store.credentials(&alice, &key).await.unwrap();
    assert_eq!(listed.len(), 3);
    // Only API keys open for the tools.
    let opened = store.api_keys(&alice, &key).await.unwrap();
    let secrets: Vec<&str> = opened.iter().map(|o| o.secret.expose_secret()).collect();
    assert_eq!(secrets, ["sk-kept-here"]);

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
    assert!(store.api_keys(&alice, &key).await.unwrap().is_empty());
}
