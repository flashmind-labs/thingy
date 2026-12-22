use super::*;
use crate::store::TestDb;
use flashmind::core::CancellationToken;

async fn call(tool: &dyn Tool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the store answers")
}

#[tokio::test]
async fn stores_then_recalls_and_a_reader_cannot_write() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let mut registry = ToolRegistry::new();
    register(&mut registry, &user, "chat");
    let memory = registry.get(NAME).expect("memory registered").clone();

    let stored = call(
        memory.as_ref(),
        json!({"action": "store", "content": "Alice prefers tea."}),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let recalled = call(memory.as_ref(), json!({"action": "recall", "query": ""})).await;
    assert!(recalled.output().contains("Alice prefers tea."));

    let reader = recall_tool(&user);
    assert_eq!(
        reader.parameters()["properties"]["action"]["enum"],
        json!(["recall", "history"])
    );
    let refused = call(
        reader.as_ref(),
        json!({"action": "store", "content": "Alice prefers coffee."}),
    )
    .await;
    assert!(!refused.is_success());
    let recalled = call(reader.as_ref(), json!({"action": "recall", "query": ""})).await;
    assert!(!recalled.output().contains("coffee"));
}

#[tokio::test]
async fn stores_merges_and_recalls_structured_refs() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let chat_a = uuid::Uuid::new_v4();
    let chat_b = uuid::Uuid::new_v4();
    let mut reg_a = ToolRegistry::new();
    register(&mut reg_a, &user, &chat_a.to_string());
    let mem_a = reg_a.get(NAME).expect("memory registered").clone();

    // Bad refs are rejected.
    let bad_chat = call(
        mem_a.as_ref(),
        json!({
            "action": "store",
            "content": "Invoice paid.",
            "refs": [{"kind": "chat", "id": "not-a-uuid"}]
        }),
    )
    .await;
    assert!(!bad_chat.is_success());

    let stored = call(
        mem_a.as_ref(),
        json!({
            "action": "store",
            "content": "Alice received the Q4 invoice from Acme.",
            "refs": [
                {"kind": "email", "source": "gmail", "id": "msg-123", "label": "Q4 Invoice"},
                {"kind": "mcp", "source": "linear", "id": "ENG-42"}
            ]
        }),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let stored_out = stored.output();
    let id = stored_out
        .strip_prefix("Stored memory ")
        .and_then(|rest| rest.split(':').next())
        .expect("stored memory id")
        .to_owned();

    // Updating from a second chat merges new refs and keeps the first chat as a ref.
    let mut reg_b = ToolRegistry::new();
    register(&mut reg_b, &user, &chat_b.to_string());
    let mem_b = reg_b.get(NAME).expect("memory registered").clone();
    let updated = call(
        mem_b.as_ref(),
        json!({
            "action": "update",
            "id": id,
            "content": "Alice paid the Q4 invoice from Acme.",
            "refs": [
                {"kind": "email", "source": "gmail", "id": "msg-123"},
                {"kind": "file", "source": "mac", "id": "/tmp/receipt.pdf"}
            ]
        }),
    )
    .await;
    assert!(updated.is_success(), "{}", updated.output());

    let recalled = call(mem_b.as_ref(), json!({"action": "recall", "query": ""})).await;
    assert!(recalled.is_success(), "{}", recalled.output());
    let recalled = recalled.output();
    assert!(recalled.contains(&format!("chat: {chat_b}")), "{recalled}");
    assert!(
        recalled.contains("email(gmail): msg-123 [Q4 Invoice]"),
        "{recalled}"
    );
    assert!(recalled.contains("mcp(linear): ENG-42"), "{recalled}");
    assert!(recalled.contains(&format!("chat: {chat_a}")), "{recalled}");
    assert!(
        recalled.contains("file(mac): /tmp/receipt.pdf"),
        "{recalled}"
    );
}
