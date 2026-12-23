use super::*;
use chrono::TimeDelta;

fn call(id: &str, name: &str) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments: serde_json::json!({}),
    }
}

#[test]
fn a_quiet_pass_keeps_its_calls_but_not_its_text() {
    let since = Utc::now();
    let mut earlier = ConversationEntry::assistant("Go to Isetan.");
    earlier.timestamp = since - TimeDelta::seconds(1);
    let mut conversation = Conversation::new();
    conversation.add(earlier);
    conversation.add(ConversationEntry::system_message("Show the map."));
    conversation.add(ConversationEntry::assistant_with_tool_calls(
        "Opening the map.",
        vec![call("m", "open_maps")],
        None,
    ));
    conversation.add(ConversationEntry::tool("m", "shown"));
    conversation.add(ConversationEntry::assistant("The map is below."));

    drop_text_since(&mut conversation, since);

    let kept: Vec<(String, usize)> = conversation
        .entries()
        .iter()
        .map(|entry| match &entry.kind {
            EntryKind::Assistant {
                content,
                tool_calls,
                ..
            } => (content.clone(), tool_calls.as_ref().map_or(0, Vec::len)),
            _ => (entry.content().to_owned(), 0),
        })
        .collect();
    assert_eq!(
        kept,
        [
            ("Go to Isetan.".to_owned(), 0),
            ("Show the map.".to_owned(), 0),
            (String::new(), 1),
            ("shown".to_owned(), 0),
        ]
    );
}

#[test]
fn the_keeper_skips_only_turns_scored_clearly_not_worth_remembering() {
    assert!(!TurnScores::worth_keeping(Some(MEMORY_WORTH - 0.01), false));
    assert!(TurnScores::worth_keeping(Some(MEMORY_WORTH), false));
    // No score, or a correction: it runs.
    assert!(TurnScores::worth_keeping(None, false));
    assert!(TurnScores::worth_keeping(Some(0.0), true));
}
