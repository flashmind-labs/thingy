use super::*;
use crate::{
    account::user::User,
    store::{Store, TestDb},
};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn alice() -> (Arc<User>, Store, TestDb) {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    (User::for_test(store.clone(), "alice"), store, db)
}

#[tokio::test]
pub(super) async fn lists_catalog_without_composio_key() {
    let (alice, store, _db) = alice().await;
    let list = alice.apps().await.unwrap();
    let slugs: Vec<&str> = list.iter().map(|a| a.slug.as_str()).collect();
    assert_eq!(
        slugs,
        [
            "gmail",
            "googlecalendar",
            "notion",
            "googledrive",
            "outlook",
            "microsoft_teams",
            "one_drive",
            "excel",
            "slack",
            "github",
            "fastmail"
        ]
    );
    let (composio, fastmail) = list.split_at(10);
    assert!(
        composio
            .iter()
            .all(|a| !a.connected && !a.configured && a.logo_url.is_none())
    );
    assert!(!fastmail[0].connected && fastmail[0].configured);
    assert_eq!(fastmail[0].kind, AppKind::Fastmail {});

    alice
        .save_mcp_credentials("fastmail", json!({"client_id": "c"}))
        .await
        .unwrap();
    let list = alice.apps().await.unwrap();
    assert!(list[10].connected);
    User::for_test(store.clone(), "bob")
        .save_mcp_credentials("fastmail", json!({"client_id": "c"}))
        .await
        .unwrap();
    assert!(alice.apps().await.unwrap()[10].connected);
}

#[tokio::test]
pub(super) async fn mcp_auth_checks_app_and_redirect() {
    let (alice, _store, _db) = alice().await;
    let error = alice
        .start_app_auth("gmail", "http://localhost:4000/callback", false)
        .await
        .unwrap_err();
    assert!(matches!(error, ApiError::BadRequest { .. }));
    let error = alice
        .start_app_auth("fastmail", "https://example.com/callback", false)
        .await
        .unwrap_err();
    assert!(matches!(error, ApiError::BadRequest { .. }));

    let error = alice.disconnect_app("fastmail").await.unwrap_err();
    assert!(matches!(error, ApiError::NotFound {}));
    alice
        .save_mcp_credentials("fastmail", json!({"client_id": "c"}))
        .await
        .unwrap();
    alice.disconnect_app("fastmail").await.unwrap();
    assert!(alice.mcp_servers().await.unwrap().is_empty());
}

#[test]
fn valid_slug_rejects_reserved_and_bad_characters() {
    assert!(valid_slug("gmail"));
    assert!(valid_slug("linear"));
    assert!(valid_slug("microsoft_teams"));
    assert!(valid_slug("hubspot-crm"));
    assert!(!valid_slug(""));
    assert!(!valid_slug("fastmail"));
    assert!(!valid_slug("mac"));
    assert!(!valid_slug("mcp:notes"));
    assert!(!valid_slug("Gmail"));
    assert!(!valid_slug("foo/bar"));
}

#[test]
fn tool_hint_maps_composio_tags() {
    let tags = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        tool_hint(&tags(&["readOnlyHint"])),
        Some(ServerHint::ReadOnly)
    );
    assert_eq!(tool_hint(&tags(&["readOnlyHint", "updateHint"])), None);
    assert_eq!(
        tool_hint(&tags(&["destructiveHint"])),
        Some(ServerHint::Destructive)
    );
    assert_eq!(
        tool_hint(&tags(&["readOnlyHint", "destructiveHint"])),
        Some(ServerHint::Destructive)
    );
    assert_eq!(tool_hint(&tags(&[])), None);
}

#[test]
fn dynamic_tools_register_into_permissions_lookup() {
    let tool = "LINEAR_TEST_DYNAMIC_LIST_ISSUES";
    permissions::register_dynamic_tools("linear", [tool]);
    assert!(matches!(
        permissions::lookup(tool),
        Some((permissions::ToolApp::Added { slug, destructive: false }, _)) if slug == "linear"
    ));
}

#[tokio::test]
async fn user_integrations_store_and_report_status() {
    use crate::account::{credentials::CredentialKey, user::UserKey};

    let (alice, store, _db) = alice().await;
    let status = alice.composio_integration().await.unwrap();
    assert!(!status.configured && !status.user_key && status.last4.is_none());

    let user_key = UserKey::for_test("alice");
    let cred_key = CredentialKey::random();
    let secret = SecretString::from("ak_test_secret_9z1a");
    store
        .save_integration(&user_key, &cred_key, "composio", &secret, "9z1a")
        .await
        .unwrap();
    assert_eq!(
        store
            .get_integration_last4(&user_key, "composio")
            .await
            .unwrap()
            .as_deref(),
        Some("9z1a")
    );
    let (opened, last4) = store
        .get_integration(&user_key, &cred_key, "composio")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(opened.expose_secret(), "ak_test_secret_9z1a");
    assert_eq!(last4, "9z1a");

    let status = alice.composio_integration().await.unwrap();
    assert!(status.configured && status.user_key && status.last4.as_deref() == Some("9z1a"));

    alice.set_composio_integration(None).await.unwrap();
    let status = alice.composio_integration().await.unwrap();
    assert!(!status.configured && !status.user_key && status.last4.is_none());
}
