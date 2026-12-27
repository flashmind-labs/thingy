use super::*;

fn parse(json: &str) -> Saved {
    serde_json::from_str(json).expect("the state parses")
}

/// A state file in a fresh directory of its own.
fn state_file(name: &str) -> StateFile {
    let dir = std::env::temp_dir().join(format!("thingy-state-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).expect("the test directory is made");
    let path = dir.join("state.json");

    if path.exists() {
        fs::remove_file(&path).expect("an earlier run's file is removed");
    }

    StateFile::new(path)
}

#[test]
fn a_signed_out_mac_is_unlinked_and_stays_so_across_launches() {
    assert!(!parse("{}").signed_out);
    assert_eq!(
        parse(r#"{"link":"linked"}"#).effective_link(),
        LinkState::Linked
    );
    let file = state_file("signed-out");
    let mut saved = file.load();
    saved.link = LinkState::Linked;
    saved.signed_out = true;
    file.save(&saved);
    // The launch after: still signed out, and the link kept for signing in.
    let again = file.load();
    assert!(again.signed_out);
    assert_eq!(again.link, LinkState::Linked);
    assert_eq!(again.effective_link(), LinkState::Unlinked);
}

#[test]
fn the_privacy_shield_starts_on_with_password_managers_blocked() {
    let saved = parse("{}");
    assert!(saved.privacy.on);
    assert!(saved.privacy.blocked.iter().any(|app| app == "1Password"));
    // A shield saved without its list keeps the preset.
    assert!(!parse(r#"{"privacy":{"on":false}}"#).privacy.on);
    assert!(
        !parse(r#"{"privacy":{"on":false}}"#)
            .privacy
            .blocked
            .is_empty()
    );

    let file = state_file("privacy");
    let mut saved = file.load();
    saved.privacy.blocked = vec!["Signal".into()];
    file.save(&saved);
    assert_eq!(file.load().privacy.blocked, vec!["Signal".to_owned()]);
}

#[test]
fn the_assistant_may_use_this_mac_until_the_user_turns_it_off() {
    assert_eq!(parse("{}").mac_access(), Access::ALL);
    assert_eq!(Saved::default().mac_access(), Access::ALL);
    let file = state_file("use-mac");
    let mut saved = file.load();
    let none = Access {
        commands: false,
        screen: false,
    };
    saved.set_mac_access(none);
    file.save(&saved);
    assert_eq!(file.load().mac_access(), none);
}

#[test]
fn the_old_switch_sets_both_groups_until_the_user_picks_them() {
    assert_eq!(parse(r#"{"use_mac":true}"#).mac_access(), Access::ALL);
    assert_eq!(
        parse(r#"{"use_mac":false}"#).mac_access(),
        Access {
            commands: false,
            screen: false,
        }
    );

    let dir = tempfile::TempDir::new().expect("a temp dir");
    let path = dir.path().join("state.json");
    let file = StateFile::new(path.clone());
    let mut saved = parse(r#"{"use_mac":true}"#);
    let commands = Access {
        commands: true,
        screen: false,
    };
    saved.set_mac_access(commands);
    file.save(&saved);
    let written: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("the file reads"))
            .expect("the file is JSON");
    assert_eq!(file.load().mac_access(), commands);
    // An older app reads the old switch: on while either group is.
    assert_eq!(written["use_mac"], serde_json::Value::Bool(true));
}

#[test]
fn a_read_only_state_file_never_writes() {
    let dir = tempfile::TempDir::new().expect("a temp dir");
    let path = dir.path().join("state.json");
    StateFile::new(path.clone()).save(&parse(r#"{"use_mac":false}"#));
    let file = StateFile::read_only(path.clone());
    let mut saved = file.load();
    assert!(!saved.mac_access().any());

    saved.set_mac_access(Access::ALL);
    file.save(&saved);
    assert!(!StateFile::new(path).load().mac_access().any());
}

#[test]
fn a_change_of_one_theme_keeps_the_other_side() {
    let mut appearance =
        parse(r#"{"appearance":{"skin":"system","light_skin":"warm"}}"#).appearance;
    appearance.apply(Appearance {
        dark_skin: Some(SkinId::from("nord".to_owned())),
        ..Appearance::default()
    });

    let id = |skin: &Option<SkinId>| skin.as_ref().map(|s| s.as_ref().to_owned());
    assert_eq!(id(&appearance.skin).as_deref(), Some("system"));
    assert_eq!(id(&appearance.light_skin).as_deref(), Some("warm"));
    assert_eq!(id(&appearance.dark_skin).as_deref(), Some("nord"));
}
