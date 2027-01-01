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
