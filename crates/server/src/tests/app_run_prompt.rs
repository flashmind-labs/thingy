use super::{Offer, system_prompt, with_instructions};
use crate::protocol::desktop::Access;

fn render(tools: &[&str], mac: Option<Access>) -> String {
    system_prompt(&Offer {
        tool: &|name| tools.contains(&name),
        mac,
        server: tools.contains(&"run_command"),
        secrets: false,
        bot: None,
    })
}

#[test]
fn a_turn_nobody_watches_gets_only_what_it_can_use() {
    // A woken turn on untrusted text: it reads, notifies and searches, nothing more.
    let tools = [
        "memory",
        "skill",
        "chat_search",
        "chat_read",
        "show",
        "send_file",
        "read_file",
        "list_mcp_servers",
        "notify_user",
        "web_search",
    ];
    let prompt = render(&tools, None);

    assert!(prompt.contains("## Nobody watching"));
    assert!(prompt.contains("## Files"));

    for gone in [
        "## Connecting apps",
        "## MCP servers",
        "## Commands and devices",
        "## Questions",
        "## Agents",
        "## Reminders and routines",
        "run_command",
        "command_session",
        "ask_secret",
        "ask_user",
        "spawn_agent",
        "connect_app",
        "schedule_once",
        "cron_create",
        "request_grant",
    ] {
        assert!(!prompt.contains(gone), "{gone} should not appear");
    }
}

#[test]
fn custom_bot_prompt_replaces_thingy_identity_and_scopes_tools() {
    let now = chrono::Utc::now();
    let bot = crate::store::BotRow {
        id: "bot-1".into(),
        user_id: "user-1".into(),
        name: "Release Scout".into(),
        description: "Tracks weekly software releases".into(),
        instructions: "Only summarize changelogs and breaking changes.".into(),
        avatar_color: "mint".into(),
        model: None,
        apps: vec![],
        mcp_servers: vec![],
        builtin_tools: vec!["web".into()],
        enabled: true,
        created_at: now,
        updated_at: now,
    };

    let prompt = system_prompt(&Offer {
        tool: &|name| name == "web_search",
        mac: None,
        server: false,
        secrets: false,
        bot: Some(&bot),
    });

    assert!(prompt.contains("You are Release Scout"));
    assert!(prompt.contains("Only summarize changelogs and breaking changes."));
    assert!(!prompt.contains("You are Thingy"));
    assert!(prompt.contains("- `web_search`"));
    assert!(!prompt.contains("- `memory`:"));
}

#[test]
fn the_users_instructions_come_last_and_only_when_written() {
    let prompt = || "Rules.".to_owned();

    assert_eq!(with_instructions(prompt(), ""), "Rules.");

    let with = with_instructions(prompt(), "Always answer in haiku.");
    assert!(with.starts_with("Rules.\n\n## User instructions"));
    assert!(with.ends_with("\n\nAlways answer in haiku."));
}

#[test]
fn long_how_to_text_stays_in_skills_the_prompt_names() {
    let prompt = render(&["run_command", "send_file", "create_webhook"], None);

    assert!(prompt.contains("`3d-scenes` skill"));
    assert!(prompt.contains("`webhook-setup` skill"));
    assert!(prompt.contains("`mac-permissions` on a Mac"));
    assert!(!prompt.contains("icosahedron"));
    assert!(!prompt.contains("X-Hub-Signature-256"));

    assert!(!render(&["web_search"], None).contains("webhook-setup"));
}

#[test]
fn the_commands_part_is_the_same_with_and_without_a_mac() {
    let tools = ["run_command", "send_file"];

    assert_eq!(render(&tools, Some(Access::ALL)), render(&tools, None));
}
