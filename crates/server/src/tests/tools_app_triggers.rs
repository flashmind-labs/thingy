use super::*;
use crate::store::TestDb;
use flashmind::core::CancellationToken;

async fn call(tool: &dyn Tool, id: &str, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new(id, args, None, &cancel))
        .await
        .expect("tool executes")
}

#[tokio::test]
async fn app_trigger_tools_validate_configuration_and_untrusted_turns() {
    let db = TestDb::new().await.unwrap();
    let user = User::for_test(db.store().await.unwrap(), "alice");

    // Listing without a Composio key returns a clear error.
    let list = ListAppTriggersTool { user: user.clone() };
    let missing = call(&list, "c1", json!({})).await;
    assert!(!missing.is_success());
    assert!(missing.output().contains("Composio is not configured"));

    // Invalid app slug is rejected before calling Composio.
    let bad_slug = call(&list, "c2", json!({ "app": "bad/slug" })).await;
    assert!(!bad_slug.is_success());
    assert!(bad_slug.output().contains("Invalid app slug"));

    // Untrusted turns cannot create or delete triggers.
    let create_untrusted = CreateAppTriggerTool {
        user: user.clone(),
        approved: Some("c3".into()),
        untrusted: true,
    };
    let denied = call(
        &create_untrusted,
        "c3",
        json!({ "app": "github", "trigger_slug": "GITHUB_COMMIT_EVENT" }),
    )
    .await;
    assert!(!denied.is_success());
    assert!(denied.output().contains("untrusted external text"));

    let delete_untrusted = DeleteAppTriggerTool {
        user: user.clone(),
        approved: Some("c4".into()),
        untrusted: true,
    };
    let denied_del = call(&delete_untrusted, "c4", json!({ "trigger_id": "ti_123" })).await;
    assert!(!denied_del.is_success());
    assert!(denied_del.output().contains("untrusted external text"));

    // Invalid trigger slug is rejected.
    let create = CreateAppTriggerTool {
        user,
        approved: None,
        untrusted: false,
    };
    let bad_trigger = call(
        &create,
        "c5",
        json!({ "app": "github", "trigger_slug": "bad slug!" }),
    )
    .await;
    assert!(!bad_trigger.is_success());
    assert!(bad_trigger.output().contains("invalid trigger_slug"));
}
