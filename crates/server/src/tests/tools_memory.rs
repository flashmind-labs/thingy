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
async fn recall_keeps_to_the_hours_asked_for() {
    use chrono::TimeZone;

    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");

    for (content, hour) in [
        ("Thingy booked a table at Lume.", 15),
        ("The user had lunch with Ana.", 13),
    ] {
        user.remember(Fact {
            content,
            category: None,
            source: MemorySource::Learned {},
            valid: None,
            origin: None,
            scope: None,
            at: Some(Utc.with_ymd_and_hms(2026, 12, 15, hour, 0, 0).unwrap()),
            kind: Some(crate::store::MemoryKind::Action),
            refs: Vec::new(),
        })
        .await
        .unwrap();
    }

    let reader = recall_tool(&user);
    let found = call(
        reader.as_ref(),
        json!({"action": "recall", "query": "", "from": "2026-12-15 15", "to": "2026-12-15 15"}),
    )
    .await;
    assert!(found.is_success(), "{}", found.output());
    let found: Value = serde_json::from_str(&found.output()).unwrap();
    let found = found.as_array().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["content"], "Thingy booked a table at Lume.");
    assert_eq!(found[0]["at"], "2026-12-15 15:00");
    assert_eq!(found[0]["kind"], "action");

    let day = call(
        reader.as_ref(),
        json!({"action": "recall", "query": "lunch Ana", "from": "2026-12-15", "to": "2026-12-15"}),
    )
    .await;
    let day: Value = serde_json::from_str(&day.output()).unwrap();
    assert_eq!(day.as_array().unwrap().len(), 2);
    assert_eq!(day[0]["content"], "The user had lunch with Ana.");
}

#[tokio::test]
async fn recall_names_the_chat_a_memory_came_from() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let chat = crate::store::test_chat("ducat");
    let mut registry = ToolRegistry::new();
    register(&mut registry, &user, &chat.to_string());
    let memory = registry.get(NAME).expect("memory registered").clone();

    let stored = call(
        memory.as_ref(),
        json!({"action": "store", "content": "Alice asked whether Ducat has contracts."}),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());
    let recalled = call(memory.as_ref(), json!({"action": "recall", "query": ""})).await;
    let recalled: Value = serde_json::from_str(&recalled.output()).unwrap();
    assert_eq!(recalled[0]["chat"], json!(chat));
    assert!(recalled[0].get("email").is_none());
}

#[tokio::test]
async fn a_bound_hides_memories_changed_from_it_on() {
    let db = TestDb::new().await.expect("test database");
    let user = User::for_test(db.store().await.expect("store"), "alice");
    let mut now = ToolRegistry::new();
    register(&mut now, &user, "chat");
    let memory = now.get(NAME).expect("memory registered").clone();
    let stored = call(
        memory.as_ref(),
        json!({"action": "store", "content": "Alice moved to Porto."}),
    )
    .await;
    assert!(stored.is_success(), "{}", stored.output());

    let mut earlier = ToolRegistry::new();
    register_before(
        &mut earlier,
        &user,
        "chat",
        Some(Utc::now() - Duration::hours(1)),
    );
    let earlier = earlier.get(NAME).expect("memory registered").clone();

    for args in [
        json!({"action": "recall", "query": ""}),
        json!({"action": "recall", "query": "Porto"}),
        json!({"action": "recall", "query": "", "from": "2000-01-01"}),
    ] {
        let recalled = call(earlier.as_ref(), args).await;
        assert!(
            !recalled.output().contains("Porto"),
            "{}",
            recalled.output()
        );
    }

    let mut later = ToolRegistry::new();
    register_before(
        &mut later,
        &user,
        "chat",
        Some(Utc::now() + Duration::hours(1)),
    );
    let later = later.get(NAME).expect("memory registered").clone();
    let recalled = call(later.as_ref(), json!({"action": "recall", "query": ""})).await;
    assert!(recalled.output().contains("Porto"), "{}", recalled.output());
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
    let id = serde_json::from_str::<Value>(&stored.output()).unwrap()["id"]
        .as_str()
        .unwrap()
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
    let recalled: Value = serde_json::from_str(&recalled.output()).unwrap();
    assert_eq!(recalled[0]["chat"], json!(chat_b));
    let refs = recalled[0]["refs"].as_array().unwrap();
    assert_eq!(refs.len(), 4, "{refs:?}");
    assert!(refs.iter().any(|r| r["kind"] == "email"
        && r["source"] == "gmail"
        && r["id"] == "msg-123"
        && r["label"] == "Q4 Invoice"));
    assert!(
        refs.iter()
            .any(|r| r["kind"] == "mcp" && r["source"] == "linear" && r["id"] == "ENG-42")
    );
    assert!(
        refs.iter()
            .any(|r| r["kind"] == "chat" && r["id"] == chat_a.to_string())
    );
    assert!(
        refs.iter()
            .any(|r| r["kind"] == "file" && r["source"] == "mac" && r["id"] == "/tmp/receipt.pdf")
    );
}
