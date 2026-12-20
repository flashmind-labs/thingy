use super::*;
use crate::store::test_db::TestDb;
use secrecy::ExposeSecret;

fn hosts(list: &[&str]) -> Vec<HostPattern> {
    list.iter().map(|host| host.parse().unwrap()).collect()
}

#[tokio::test]
async fn a_secret_is_sealed_listed_without_its_value_and_changed() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let key = CredentialKey::random();
    let name: SecretName = "GITHUB_TOKEN".parse().unwrap();
    let value = SecretString::from("fake-value-1");

    let added = store
        .add_secret(&alice, &key, &name, &value, &hosts(&["api.github.com"]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(added.name, "GITHUB_TOKEN");
    assert_eq!(added.hosts, ["api.github.com"]);
    assert!(!added.unreadable);

    // A second by the same name is refused.
    let again = store
        .add_secret(&alice, &key, &name, &value, &hosts(&["x.example.com"]))
        .await
        .unwrap();
    assert!(again.is_none());

    // The sealed bytes never hold the value.
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT secret FROM secrets")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert!(memchr::memmem::find(&sealed, b"fake-value-1").is_none());

    let new_hosts = hosts(&["*.github.com"]);
    let new_value = SecretString::from("fake-value-2");
    let changed = store
        .update_secret(
            &alice,
            &key,
            "GITHUB_TOKEN",
            SecretChange {
                hosts: Some(&new_hosts),
                value: Some(&new_value),
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(changed.hosts, ["*.github.com"]);

    let opened = store.open_secrets(&alice, &key).await.unwrap();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].value.expose_secret(), "fake-value-2");
    assert!(opened[0].hosts[0].matches("api.github.com"));

    // Another user sees none, and another key opens none.
    let bob = UserKey::for_test("bob");
    assert!(store.secrets(&bob, &key).await.unwrap().is_empty());
    let other = CredentialKey::random();
    assert!(store.secrets(&alice, &other).await.unwrap()[0].unreadable);
    assert!(store.open_secrets(&alice, &other).await.unwrap().is_empty());

    assert!(store.delete_secret(&alice, "GITHUB_TOKEN").await.unwrap());
    assert!(!store.delete_secret(&alice, "GITHUB_TOKEN").await.unwrap());
    assert!(
        store
            .update_secret(
                &alice,
                &key,
                "GITHUB_TOKEN",
                SecretChange {
                    hosts: None,
                    value: None
                }
            )
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn always_allows_are_kept_per_secret_and_host_and_go_with_them() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let bob = UserKey::for_test("bob");
    let key = CredentialKey::random();
    let name: SecretName = "GITHUB_TOKEN".parse().unwrap();
    let value = SecretString::from("fake-value-1");
    let both = hosts(&["api.github.com", "*.github.com"]);
    let listed = |allows: Vec<SecretAllow>| {
        allows
            .into_iter()
            .map(|allow| (allow.name, allow.host))
            .collect::<Vec<_>>()
    };

    store
        .add_secret(&alice, &key, &name, &value, &both)
        .await
        .unwrap()
        .unwrap();
    store
        .add_secret(&bob, &key, &name, &value, &both)
        .await
        .unwrap()
        .unwrap();

    // Hosts the secret does not list are left out; a missing secret says so.
    let asked = hosts(&["api.github.com", "evil.example.com"]);
    assert!(
        store
            .allow_secret(&alice, "GITHUB_TOKEN", &asked)
            .await
            .unwrap()
    );
    assert!(
        store
            .allow_secret(&alice, "GITHUB_TOKEN", &asked)
            .await
            .unwrap()
    );
    assert!(!store.allow_secret(&alice, "NOPE", &asked).await.unwrap());
    assert_eq!(
        listed(store.secret_allows(&alice).await.unwrap()),
        [("GITHUB_TOKEN".to_owned(), "api.github.com".to_owned())]
    );
    assert!(store.secret_allows(&bob).await.unwrap().is_empty());

    // Bob cannot take back Alice's.
    assert!(
        !store
            .forget_secret_allow(&bob, "GITHUB_TOKEN", "api.github.com")
            .await
            .unwrap()
    );

    // A host the secret no longer lists takes its allow with it.
    store
        .allow_secret(&alice, "GITHUB_TOKEN", &both)
        .await
        .unwrap();
    let narrow = hosts(&["*.github.com"]);
    let change = SecretChange {
        hosts: Some(&narrow),
        value: None,
    };
    store
        .update_secret(&alice, &key, "GITHUB_TOKEN", change)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        listed(store.secret_allows(&alice).await.unwrap()),
        [("GITHUB_TOKEN".to_owned(), "*.github.com".to_owned())]
    );

    // Taken back once; a second time there is none.
    assert!(
        store
            .forget_secret_allow(&alice, "GITHUB_TOKEN", "*.github.com")
            .await
            .unwrap()
    );
    assert!(
        !store
            .forget_secret_allow(&alice, "GITHUB_TOKEN", "*.github.com")
            .await
            .unwrap()
    );

    // Deleting a secret deletes its allows.
    store
        .allow_secret(&bob, "GITHUB_TOKEN", &both)
        .await
        .unwrap();
    assert!(store.delete_secret(&bob, "GITHUB_TOKEN").await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM secret_allows")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
