use super::*;
use crate::apps::permissions;
use flashmind::{core::ConversationEntry, types::ToolCall};
use serde_json::json;

fn calls(name: &str) -> Conversation {
    let mut chat = Conversation::new();
    chat.add(ConversationEntry::user("go"));
    chat.add(ConversationEntry::assistant_with_tool_calls(
        "",
        vec![ToolCall {
            id: "call-1".to_owned(),
            name: name.to_owned(),
            arguments: json!({"id": "x"}),
        }],
        None,
    ));
    chat
}

#[test]
fn released_apps_and_waiting_calls_keep_old_tool_names() {
    {
        let mut chat = calls("create_webhook");
        update_calls(&mut chat);
        assert_eq!(permissions::open_calls(&chat)[0].name, "webhook_create");

        let mut chat = calls("web_search");
        update_calls(&mut chat);
        assert_eq!(permissions::open_calls(&chat)[0].name, "web_search");
    }

    {
        let heard = |name: &str| match for_apps(RunEvent::ToolResult {
            name: name.to_owned(),
            call_id: "c".to_owned(),
            output: String::new(),
            success: true,
        }) {
            RunEvent::ToolResult { name, .. } => name,
            other => panic!("{other:?}"),
        };

        assert_eq!(heard("dashboard_save"), "save_dashboard");
        assert_eq!(heard("bot_create"), "create_bot");
        assert_eq!(heard("webhook_create"), "webhook_create");
    }
}
