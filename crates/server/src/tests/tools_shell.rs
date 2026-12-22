use super::*;
use crate::{
    apps::permissions::lookup,
    tools::devices::{MacAccess, ServerAccess},
};

/// Always or a turn's Mac allow must never cover a command: only
/// `ASKS_BEFORE_RUNNING` decides whether it asks.
#[test]
fn commands_are_not_under_the_rules() {
    for tool in [NAME, MAC_NAME, SERVER_NAME] {
        assert!(lookup(tool).is_none(), "{tool} is under the rules");
    }
}

#[test]
fn the_card_shows_the_command_and_its_folder() {
    let call = Call::try_from(&json!({"command": "brew upgrade", "cwd": "/tmp"})).unwrap();
    let card = call.card();
    let shown: Vec<(&str, &str)> = card
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();

    assert!(!card.action.starts_with("install "));
    assert_eq!(shown, [("Runs", "brew upgrade"), ("In", "/tmp")]);
}

#[test]
fn a_brew_install_asks_with_the_homebrew_card() {
    for command in [
        "brew install ripgrep",
        "brew install --cask firefox",
        "cd /tmp && brew reinstall jq",
        "HOMEBREW_NO_AUTO_UPDATE=1 /opt/homebrew/bin/brew install wget",
        "brew update; brew install gh",
    ] {
        assert!(installs_with_brew(command), "{command}");
    }

    for command in [
        "brew list",
        "brew search ripgrep",
        "brew info install",
        "echo brew install",
        "npm install",
    ] {
        assert!(!installs_with_brew(command), "{command}");
    }

    let call = Call::try_from(&json!({"command": "brew install --cask firefox"})).unwrap();
    let card = call.card();
    assert_eq!(card.app, BREW_APP);
    assert!(card.action.starts_with("install "));
}

fn devices(server: ServerAccess, mac: MacAccess) -> Arc<Devices> {
    Arc::new(Devices {
        server,
        workspace: "/data/workspace".into(),
        mac_name: Some("Sam's Mac".to_owned()),
        mac,
    })
}

async fn run(tool: &RunCommandTool, args: Value) -> ToolResult {
    let cancel = tokio_util::sync::CancellationToken::new();
    tool.execute(ToolContext::new("run", args, None, &cancel))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_device_that_is_not_there_or_not_allowed_says_why() {
    let tool = RunCommandTool::new(devices(ServerAccess::Runs, MacAccess::FilesOff), None, None);
    assert!(tool.description().contains("\"Sam's Mac\""));

    let off = run(&tool, json!({"command": "ls", "device": "mac"})).await;
    assert!(!off.is_success() && !off.is_interrupt());
    assert!(off.output().contains("Sam's Mac"), "{}", off.output());

    let unknown = run(&tool, json!({"command": "ls", "device": "iPad"})).await;
    assert!(
        unknown.output().contains("\"iPad\""),
        "{}",
        unknown.output()
    );

    let untrusted = RunCommandTool::new(
        devices(ServerAccess::Untrusted, MacAccess::Untrusted),
        None,
        None,
    );
    let refused = run(&untrusted, json!({"command": "ls"})).await;
    assert!(
        refused.output().contains("incoming text"),
        "{}",
        refused.output()
    );
}

#[tokio::test]
async fn without_a_device_it_runs_on_the_server() {
    let tool = RunCommandTool::new(
        devices(ServerAccess::Runs, MacAccess::NotConnected),
        None,
        None,
    );

    let ran = run(&tool, json!({"command": "echo here", "cwd": "/tmp"})).await;
    assert!(ran.is_success(), "{}", ran.output());
    assert!(ran.output().contains("here"), "{}", ran.output());
    assert_eq!(
        tool.humanize(&json!({"command": "ls"})),
        "Running ls on the server"
    );
    assert_eq!(
        tool.humanize(&json!({"command": "ls", "device": "mac"})),
        "Running ls on mac"
    );
}
