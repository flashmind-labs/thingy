use super::*;
use crate::{
    account::user::UserKey,
    store::{TestDb, test_chat, test_turn},
};
use chrono::{TimeZone, Utc};
use flashmind::core::CancellationToken;

async fn call(tool: &dyn Tool, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the store answers")
}

fn millis(hour: u32) -> i64 {
    Utc.with_ymd_and_hms(2026, 12, 17, hour, 5, 0)
        .unwrap()
        .timestamp_millis()
}

#[tokio::test]
async fn reads_another_chat_of_the_same_user_only() {
    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store");
    let alice = User::for_test(store.clone(), "alice");
    let (here, earlier, bobs) = (test_chat("here"), test_chat("ducat"), test_chat("bob"));
    let key = UserKey::for_test("alice");
    test_turn(&store, &key, here, "Hello again", millis(21))
        .await
        .unwrap();
    test_turn(
        &store,
        &key,
        earlier,
        "Does Ducat have contracts?",
        millis(18),
    )
    .await
    .unwrap();
    test_turn(
        &store,
        &key,
        earlier,
        "Can its deposits be audited?",
        millis(20),
    )
    .await
    .unwrap();
    test_turn(
        &store,
        &UserKey::for_test("bob"),
        bobs,
        "Bob's secret",
        millis(20),
    )
    .await
    .unwrap();
    let read = ChatReadTool {
        user: alice.clone(),
        chat: here,
    };
    let search = ChatSearchTool {
        user: alice.clone(),
        chat: here,
    };

    // The default stays this chat.
    let own = call(&read, json!({})).await;
    assert!(own.output().contains("Hello again"), "{}", own.output());

    // Another of hers from the memory's hour on.
    let other = call(
        &read,
        json!({"chat": earlier.to_string(), "at": "2026-12-17 20"}),
    )
    .await;
    assert!(other.is_success(), "{}", other.output());
    assert!(other.output().contains("audited"), "{}", other.output());
    assert!(!other.output().contains("contracts"), "{}", other.output());
    let found = call(
        &search,
        json!({"query": "ducat", "chat": earlier.to_string()}),
    )
    .await;
    assert!(found.output().contains("Does Ducat"), "{}", found.output());

    // Bob's chat, a deleted one and a bad id are refused.
    for chat in [bobs.to_string(), test_chat("gone").to_string()] {
        let refused = call(&read, json!({"chat": chat})).await;
        assert!(!refused.is_success());
        assert!(!refused.output().contains("secret"));
        assert!(
            refused.output().contains("no chat with that id"),
            "{}",
            refused.output()
        );
        let refused = call(&search, json!({"query": "secret", "chat": chat})).await;
        assert!(!refused.is_success());
    }
    assert!(!call(&read, json!({"chat": "not-an-id"})).await.is_success());
}
