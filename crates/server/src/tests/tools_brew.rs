use super::*;
use crate::apps::permissions::lookup;
use serde_json::json;

#[test]
fn the_card_says_what_is_installed_and_the_command() {
    let card = BrewInstallTool::card(&"firefox".parse().unwrap(), true);
    let shown: Vec<(&str, &str)> = card
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();

    assert_eq!(card.action, ACTION);
    assert!(card.action.starts_with("install "));
    assert_eq!(
        shown,
        [
            ("Install", "firefox"),
            ("What", "A Mac app (cask)"),
            ("Runs", "brew install --cask firefox"),
        ]
    );
}

#[test]
fn a_name_that_brew_would_read_as_an_option_is_refused() {
    assert!(name_arg(&json!({"name": "ripgrep"}), "name").is_ok());
    assert!(name_arg(&json!({"name": "--force"}), "name").is_err());
    assert!(name_arg(&json!({"name": "a; rm -rf ~"}), "name").is_err());
    assert!(name_arg(&json!({}), "name").is_err());
}

/// Always or a turn's Mac allow must never cover an install: these tools
/// are outside the rules, so an answer saves nothing for them.
#[test]
fn installs_are_not_under_the_rules() {
    for tool in [INSTALL, SEARCH, crate::tools::install_skill::NAME] {
        assert!(lookup(tool).is_none(), "{tool} is under the rules");
    }
}
