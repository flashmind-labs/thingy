use super::*;
use crate::apps::permissions;
use flashmind::{core::ConversationEntry, types::ToolCall};
use serde_json::json;
use std::collections::HashSet;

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
fn a_waiting_call_of_an_old_name_runs_the_renamed_tool() {
    let mut chat = calls("create_webhook");
    update_calls(&mut chat);
    assert_eq!(permissions::open_calls(&chat)[0].name, "webhook_create");

    let mut chat = calls("web_search");
    update_calls(&mut chat);
    assert_eq!(permissions::open_calls(&chat)[0].name, "web_search");
}

#[test]
fn apps_hear_the_old_name_only_of_results_they_watch() {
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

#[test]
fn no_name_is_both_old_and_new_and_every_watched_one_was_renamed() {
    let old: HashSet<&str> = RENAMED.iter().map(|(old, _)| *old).collect();
    let now: HashSet<&str> = RENAMED.iter().map(|(_, now)| *now).collect();

    assert_eq!(old.len(), RENAMED.len());
    assert_eq!(now.len(), RENAMED.len());
    assert!(old.is_disjoint(&now));
    assert!(WATCHED.iter().all(|name| old.contains(name)));
}
