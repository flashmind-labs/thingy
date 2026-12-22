use super::{Offer, system_prompt};
use crate::protocol::desktop::Access;

/// The tools a typed turn on the desktop gets with every capability on, the Mac included.
const EVERYTHING: &[&str] = &[
    "memory",
    "skill",
    "get_time",
    "js",
    "chat_search",
    "chat_read",
    "show",
    "schedule_once",
    "cron_create",
    "send_file",
    "read_file",
    "run_command",
    "command_session",
    "ask_secret",
    "ask_user",
    "spawn_agent",
    "connect_app",
    "add_mcp_server",
    "list_mcp_servers",
    "remove_mcp_server",
    "list_webhooks",
    "create_webhook",
    "update_webhook",
    "delete_webhook",
    "set_public_url",
    "verify_public_url",
    "request_grant",
    "web_search",
    "web_scrape",
    "mac_look",
    "mac_open",
    "chrome_read",
];

fn render(tools: &[&str], mac: Option<Access>) -> String {
    system_prompt(&Offer {
        tool: &|name| tools.contains(&name),
        mac,
        server: tools.contains(&"run_command"),
        secrets: false,
        bot: None,
    })
}

fn without<'a>(tools: &[&'a str], gone: &[&str]) -> Vec<&'a str> {
    tools
        .iter()
        .copied()
        .filter(|tool| !gone.contains(tool))
        .collect()
}

const SCREEN_TOOLS: &[&str] = &["mac_look", "mac_open", "chrome_read"];

#[test]
fn everything_on_explains_every_part() {
    let prompt = render(EVERYTHING, Some(Access::ALL));

    for heading in [
        "## How Thingy works",
        "## Which tool for what",
        "## What the user sees and approves",
        "## Connecting apps",
        "## MCP servers",
        "## Webhooks and custom domains",
        "## Files",
        "## Commands and devices",
        "## The user's Mac screen",
        "## Questions",
        "## Agents",
        "## Reminders and routines",
        "## Pictures",
    ] {
        assert!(prompt.contains(heading), "missing {heading}");
    }

    // OpenUI instructions live in the built-in `openui` skill, not the base system prompt.
    assert!(!prompt.contains("## Interface blocks"));

    assert!(prompt.contains("`ask_secret`"));
    assert!(prompt.contains("Homebrew"));
    assert!(prompt.contains("`request_grant`"));
    assert!(!prompt.contains("does not let you"));
    assert!(!prompt.contains("## Nobody watching"));
    // Asking in the chat before acting is for the Mac's screen alone, said once.
    assert_eq!(prompt.matches("ask the user in the chat").count(), 1);
    assert!(prompt.contains("pressed Stop"));
    assert!(prompt.contains("never send or act on a guess"));
    assert!(prompt.contains("without\nrefusing or lecturing them to revoke it"));
}

#[test]
fn the_reply_length_is_said_once_and_last() {
    let prompt = render(EVERYTHING, Some(Access::ALL));
    let last = prompt.rfind("\n## ").expect("the prompt has headings");

    assert!(prompt[last..].starts_with("\n## Reply length"));
    assert_eq!(prompt.matches("under 60 words").count(), 1);
}

#[test]
fn a_turn_without_the_mac_says_nothing_of_it() {
    let tools = without(EVERYTHING, SCREEN_TOOLS);
    let prompt = render(&tools, None);

    assert!(prompt.contains("## Commands and devices"));
    assert!(prompt.contains("`command_session`"));
    assert!(!prompt.contains("## The user's Mac screen"));
    assert!(!prompt.contains("mac_look"));
    assert!(!prompt.contains("chrome_"));
    assert!(!prompt.contains("Homebrew"));
    assert!(!prompt.contains("does not let you"));
}

#[test]
fn a_mac_kept_to_commands_names_no_screen_tool() {
    let tools = without(EVERYTHING, SCREEN_TOOLS);
    let prompt = render(
        &tools,
        Some(Access {
            commands: true,
            screen: false,
        }),
    );

    assert!(prompt.contains("Homebrew"));
    assert!(prompt.contains("does not let you see the screen"));
    assert!(!prompt.contains("mac_look"));
    assert!(!prompt.contains("chrome_"));
}

#[test]
fn a_mac_kept_to_the_screen_says_its_commands_are_off() {
    let prompt = render(
        EVERYTHING,
        Some(Access {
            commands: false,
            screen: true,
        }),
    );

    assert!(prompt.contains("## The user's Mac screen"));
    assert!(prompt.contains("does not let you run commands"));
    assert!(!prompt.contains("Homebrew"));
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
fn run_command_offered_only_to_say_commands_are_off_is_not_explained() {
    // Local mode: the server runs no commands and the Mac keeps them off.
    let prompt = system_prompt(&Offer {
        tool: &|name| EVERYTHING.contains(&name),
        mac: Some(Access {
            commands: false,
            screen: true,
        }),
        server: false,
        secrets: false,
        bot: None,
    });

    assert!(prompt.contains("does not let you run commands"));
    assert!(!prompt.contains("## Commands and devices"));
    assert!(!prompt.contains("run_command"));
}

#[test]
fn an_app_without_secret_cards_says_to_run_the_login_by_hand() {
    let tools = without(EVERYTHING, &["ask_secret"]);
    let prompt = render(&tools, Some(Access::ALL));

    assert!(!prompt.contains("`ask_secret`"));
    assert!(prompt.contains("run that step themselves in a terminal"));
}

#[test]
fn the_guide_drops_items_for_tools_not_offered() {
    let prompt = render(&["memory", "send_file"], None);

    assert!(prompt.contains("- `memory`:"));
    assert!(prompt.contains("- The user's own mail"));
    assert!(!prompt.contains("- `web_search`"));
    // The item's second line goes with it.
    assert!(!prompt.contains("when a snippet is not enough"));
    // Non-tool inline code stays intact.
    assert!(prompt.contains("fenced `mermaid`"));
}

/// Tool names that were renamed or merged away; nothing the model reads may name them.
pub(crate) const STALE: &[&str] = &[
    "mac_run_command",
    "server_run_command",
    "mac_save_file",
    "server_save_file",
    "attach_file",
    "mac_path",
    "server_path",
    "mac_brew_install",
];

#[test]
fn no_prompt_names_a_stale_tool() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("prompts");
    let mut files = vec![dir.clone()];
    let mut read = 0;

    while let Some(path) = files.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("the prompts folder reads") {
                files.push(entry.expect("an entry").path());
            }
            continue;
        }

        let text = std::fs::read_to_string(&path).expect("a prompt reads");
        read += 1;

        for stale in STALE {
            assert!(!text.contains(stale), "{} names {stale}", path.display());
        }
    }

    assert!(read > 10, "only {read} prompts read");
}

#[test]
fn saved_secrets_are_explained_only_when_run_command_takes_them() {
    let offer = |secrets| {
        system_prompt(&Offer {
            tool: &|name| name == "run_command",
            mac: None,
            server: true,
            secrets,
            bot: None,
        })
    };

    assert!(offer(true).contains("Thingy's proxy"));
    assert!(!offer(false).contains("Thingy's proxy"));
    assert!(!offer(true).contains("No saved secret is available"));
    assert!(offer(false).contains("Settings > Secrets"));
}

#[test]
fn inline_visual_instructions_and_3d_example_survive_tool_filtering() {
    let prompt = render(&[], None);

    for needle in [
        "Diagrams, drawings and 3D scenes:",
        "**Mermaid** (fenced `mermaid`):",
        "**2D SVG drawing** (fenced `svg`):",
        "**Interactive 3D scene** (fenced `3d`):",
        "```3d",
        "\"spin\": [240, 0, 0]",
    ] {
        assert!(prompt.contains(needle), "missing {needle}");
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
