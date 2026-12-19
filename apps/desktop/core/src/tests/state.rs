use super::*;

fn parse(json: &str) -> Saved {
    serde_json::from_str(json).expect("the state parses")
}

#[test]
fn a_notice_is_only_a_notification_until_the_user_picks_otherwise() {
    assert_eq!(parse("{}").notice_voice(), NoticeVoice::Off);
    assert_eq!(
        parse(r#"{"voice_notes":true}"#).notice_voice(),
        NoticeVoice::Off
    );
    assert_eq!(
        parse(r#"{"voice_notes":false}"#).notice_voice(),
        NoticeVoice::Off
    );
    assert_eq!(
        parse(r#"{"voice_notes":true,"notice_voice":"aloud"}"#).notice_voice(),
        NoticeVoice::Aloud
    );
}

#[test]
fn the_pause_before_sending_is_one_second_until_picked() {
    use std::time::Duration;

    assert_eq!(parse("{}").pause_length, PauseLength::Normal);
    assert_eq!(
        parse(r#"{"pause_length":"short"}"#).pause_length,
        PauseLength::Short
    );
    assert_eq!(
        Duration::from(PauseLength::Short),
        Duration::from_millis(600)
    );
    assert_eq!(Duration::from(PauseLength::Normal), Duration::from_secs(1));
    assert_eq!(
        Duration::from(PauseLength::Long),
        Duration::from_millis(1500)
    );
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
fn zoom_stays_in_range() {
    assert_eq!(parse("{}").zoom.percent(), 100);
    assert_eq!(parse(r#"{"zoom":130}"#).zoom.percent(), 130);
    assert_eq!(parse(r#"{"zoom":900}"#).zoom.percent(), 200);
    assert_eq!(Zoom::new(10).percent(), 70);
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
fn a_choice_keeps_the_old_switch_in_step() {
    let mut saved = Saved::default();
    saved.set_notice_voice(NoticeVoice::Off);
    assert!(!saved.voice_notes);
    saved.set_notice_voice(NoticeVoice::Aloud);
    assert!(saved.voice_notes);
    let json = serde_json::to_string(&saved).expect("the state serializes");
    assert_eq!(parse(&json).notice_voice(), NoticeVoice::Aloud);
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
fn the_window_frame_is_kept_across_launches() {
    assert_eq!(parse("{}").window, None);
    let file = state_file("window");
    let mut saved = file.load();
    let frame = WindowFrame {
        x: 120.0,
        y: 64.5,
        width: 1100.0,
        height: 760.0,
    };
    saved.window = Some(frame);
    file.save(&saved);
    assert_eq!(file.load().window, Some(frame));
}

#[test]
fn appearance_is_unset_until_picked_and_a_change_keeps_what_it_leaves_out() {
    assert_eq!(parse("{}").appearance, Appearance::default());

    let saved = parse(r#"{"appearance":{"skin":"paper","detail":"full","side_width":900}}"#);
    assert_eq!(
        saved.appearance.skin,
        Some(SkinId::from("paper".to_owned()))
    );
    assert_eq!(saved.appearance.detail, Some(Detail::Full));
    assert_eq!(
        saved.appearance.side_width.map(SideWidth::pixels),
        Some(420)
    );
    assert_eq!(
        parse(r#"{"appearance":{"detail":"most"}}"#)
            .appearance
            .detail,
        None
    );

    let mut appearance = saved.appearance;
    appearance.apply(Appearance {
        side_width: Some(SideWidth::new(10)),
        ..Appearance::default()
    });
    assert_eq!(appearance.skin, Some(SkinId::from("paper".to_owned())));
    assert_eq!(appearance.side_width, Some(SideWidth::new(180)));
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
