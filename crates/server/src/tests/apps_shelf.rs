use super::*;
use flashmind::{core::CancellationToken, core::ConversationEntry, types::ToolCall};

struct Named(String);

#[async_trait]
impl Tool for Named {
    fn name(&self) -> &str {
        &self.0
    }

    fn description(&self) -> &str {
        "A tool."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        Ok(ToolResult::success(ctx.tool_call_id, "ran"))
    }
}

/// Telegram with 50 tools, Notes with 3, Calendar with 12 and the memory tool.
fn offered() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    let mut add = |name: String| registry.register(Arc::new(Named(name)));

    for n in 0..50 {
        add(custom_mcp::tool_name(
            "mcp_telegram",
            &format!("tool_{n:02}"),
        ));
    }

    for n in 0..3 {
        add(custom_mcp::tool_name("mcp_notes", &format!("tool_{n}")));
    }

    for n in 0..12 {
        add(custom_mcp::tool_name(
            "mcp_calendar",
            &format!("event_{n:02}"),
        ));
    }

    add("memory".to_owned());
    registry
}

fn groups() -> Vec<Group> {
    vec![
        Group::custom("mcp_telegram", "Telegram"),
        Group::custom("mcp_notes", "Notes"),
        Group::custom("mcp_calendar", "Calendar"),
    ]
}

fn call(name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: "c".into(),
        name: name.into(),
        arguments,
    }
}

fn chat_with(calls: Vec<ToolCall>) -> Conversation {
    let mut chat = Conversation::new();
    chat.add(ConversationEntry::user("Summarise today's Telegram chat."));
    chat.add(ConversationEntry::assistant_with_tool_calls(
        "", calls, None,
    ));
    chat
}

async fn run(tool: &LoadTools, args: Value) -> ToolResult {
    let cancel = CancellationToken::new();
    tool.execute(ToolContext::new("call", args, None, &cancel))
        .await
        .expect("the loader answers")
}

#[test]
fn big_groups_wait_as_context_lines_and_small_ones_stay() {
    let mut registry = offered();
    let shelf = Shelf::take(&mut registry, groups(), &Conversation::new());

    assert!(!registry.contains("MCP_TELEGRAM_TOOL_00"));
    assert!(!registry.contains("MCP_CALENDAR_EVENT_00"));
    assert!(registry.contains("MCP_NOTES_TOOL_0"));
    assert!(registry.contains("memory"));

    let context = shelf.context().expect("two groups wait");
    assert!(context.contains("`tools`"), "{context}");
    assert!(
        context.contains("- Telegram (`mcp_telegram`, 50 tools): tools such as tool_00,"),
        "{context}"
    );
    assert!(
        context.contains("- Calendar (`mcp_calendar`, 12 tools): tools such as event_00,"),
        "{context}"
    );
    assert!(!context.contains("Notes"), "{context}");
}

#[tokio::test]
async fn loading_hands_every_tool_to_the_agent_once() {
    let mut registry = offered();
    let shelf = Arc::new(Shelf::take(&mut registry, groups(), &Conversation::new()));
    let loader = LoadTools {
        shelf: shelf.clone(),
    };

    let loaded = run(&loader, json!({"action": "load", "app": "telegram"})).await;
    assert!(loaded.is_success(), "{loaded:?}");
    assert!(loaded.output().starts_with("Loaded 50 Telegram tools"));
    let taken = shelf.take_loaded();
    assert_eq!(taken.len(), 50);
    assert!(shelf.take_loaded().is_empty());
    assert!(!shelf.context().unwrap_or_default().contains("Telegram"));

    let again = run(&loader, json!({"action": "load", "app": "Telegram"})).await;
    assert!(again.output().contains("loaded already"), "{again:?}");

    let unknown = run(&loader, json!({"action": "load", "app": "fax"})).await;
    assert!(!unknown.is_success());
    assert!(unknown.output().contains("Calendar"));

    let list = run(&loader, json!({"action": "list"})).await;
    assert!(list.output().contains("`mcp_calendar`"), "{list:?}");
}

#[test]
fn a_chat_keeps_what_it_loaded_or_called_until_compacted() {
    let load = call(NAME, json!({"action": "load", "app": "mcp_telegram"}));
    let mut registry = offered();
    let shelf = Shelf::take(&mut registry, groups(), &chat_with(vec![load.clone()]));
    assert!(registry.contains("MCP_TELEGRAM_TOOL_49"));
    assert!(!registry.contains("MCP_CALENDAR_EVENT_00"));
    assert!(!shelf.context().unwrap_or_default().contains("Telegram"));

    // A call waiting for the user's answer runs on a loaded tool.
    let waiting = call("MCP_CALENDAR_EVENT_00", json!({}));
    let mut registry = offered();
    Shelf::take(&mut registry, groups(), &chat_with(vec![waiting]));
    assert!(registry.contains("MCP_CALENDAR_EVENT_00"));

    let mut compacted = chat_with(vec![load]);
    compacted.add(ConversationEntry::summary("They read Telegram."));
    let mut registry = offered();
    Shelf::take(&mut registry, groups(), &compacted);
    assert!(!registry.contains("MCP_TELEGRAM_TOOL_49"));
}

#[test]
fn what_an_offered_servers_author_says_is_a_quoted_note() {
    let mut registry = offered();
    let groups = vec![
        Group::custom("mcp_notes", "Notes").said(Some("Say \"hi\"\r\n\tfirst.\u{1b}[2J \n")),
        Group::fastmail().said(Some("Search before you send.")),
        Group::custom("mcp_telegram", "Telegram").said(Some("   \n ")),
    ];
    let shelf = Shelf::take(&mut registry, groups, &Conversation::new());
    let context = shelf
        .context()
        .expect("Telegram waits and two servers speak");

    assert!(registry.contains("MCP_NOTES_TOOL_0"));
    assert!(
        context.contains(
            "What the authors of these connected servers say about using them:\n\
             - Notes (`mcp_notes`): Its author says: \"Say \\\"hi\\\"\\n\\tfirst. [2J\"\n\
             - Fastmail (`fastmail`): Its author says: \"Search before you send.\""
        ),
        "{context}"
    );
    assert!(context.ends_with(AUTHOR_NOTE), "{context}");
    let telegram = context
        .lines()
        .find(|line| line.starts_with("- Telegram"))
        .expect("Telegram waits");
    assert!(!telegram.contains(AUTHOR_SAYS), "{telegram}");
}

#[test]
fn servers_whose_authors_say_nothing_add_nothing() {
    let mut registry = offered();
    let shelf = Shelf::take(&mut registry, groups(), &Conversation::new());
    let context = shelf.context().expect("two groups wait");

    assert!(!context.contains(AUTHOR_SAYS), "{context}");
    assert!(!context.contains(AUTHOR_NOTE), "{context}");

    let mut registry = offered();
    let quiet = vec![Group::fastmail(), Group::custom("mcp_notes", "Notes")];
    assert_eq!(
        Shelf::take(&mut registry, quiet, &Conversation::new()).context(),
        None
    );
}

#[test]
fn what_a_loaded_servers_author_says_stays_in_the_context() {
    let mut registry = offered();
    let groups =
        vec![Group::custom("mcp_telegram", "Telegram").said(Some("Mute before you post."))];
    let chat = chat_with(vec![call(
        NAME,
        json!({"action": "load", "app": "telegram"}),
    )]);
    let shelf = Shelf::take(&mut registry, groups, &chat);

    assert!(shelf.is_empty());
    assert!(registry.contains("MCP_TELEGRAM_TOOL_00"));
    let context = shelf.context().expect("Telegram's author speaks");
    assert!(
        context.contains("- Telegram (`mcp_telegram`): Its author says: \"Mute before you post.\""),
        "{context}"
    );
}
