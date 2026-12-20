use super::*;
use crate::{
    apps::permissions::lookup,
    tools::devices::{MacAccess, ServerAccess},
};

#[test]
fn a_call_reads_its_command_folder_and_timeout() {
    assert_eq!(
        Call::try_from(&json!({"command": " ls -la ", "cwd": "~/work", "timeout_secs": 30})),
        Ok(Call {
            command: "ls -la".into(),
            cwd: Some("~/work".into()),
            timeout_secs: 30,
            device: None,
            secrets: Vec::new(),
        })
    );

    let bare = Call::try_from(&json!({"command": "pwd", "cwd": ""})).unwrap();
    assert_eq!(bare.cwd, None);
    assert_eq!(bare.timeout_secs, DEFAULT_TIMEOUT_SECS);

    let long = Call::try_from(&json!({"command": "make", "timeout_secs": 100_000})).unwrap();
    assert_eq!(long.timeout_secs, COMMAND_TIMEOUT_MAX_SECS);

    let on = Call::try_from(&json!({"command": "pwd", "device": " Sam's Mac "})).unwrap();
    assert_eq!(on.device.as_deref(), Some("Sam's Mac"));

    assert!(Call::try_from(&json!({"command": "  "})).is_err());
    assert!(Call::try_from(&json!({})).is_err());
}

#[test]
fn the_model_reads_how_it_ended_and_both_streams() {
    let run = CommandRun {
        exit_code: Some(2),
        stdout: String::new(),
        stderr: "ls: nope: No such file or directory".into(),
        timed_out: false,
    };
    assert_eq!(
        report(&run),
        "Exit code 2.\nstdout: (nothing)\nstderr:\nls: nope: No such file or directory"
    );

    let late = CommandRun {
        timed_out: true,
        exit_code: None,
        ..run
    };
    assert!(report(&late).starts_with("It ran out of time"));
}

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
async fn an_agent_has_no_sessions() {
    let tool = RunCommandTool::new(
        devices(ServerAccess::Runs, MacAccess::NotConnected),
        None,
        None,
    );
    let started = run(&tool, json!({"command": "bash", "interactive": true})).await;
    assert!(!started.is_success());
    assert!(
        started.output().contains("not available"),
        "{}",
        started.output()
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
