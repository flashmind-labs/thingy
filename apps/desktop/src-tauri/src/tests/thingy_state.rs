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
fn the_assistant_may_use_this_mac_until_the_user_turns_it_off() {
    assert!(parse("{}").use_mac);
    assert!(Saved::default().use_mac);
    let file = state_file("use-mac");
    let mut saved = file.load();
    saved.use_mac = false;
    file.save(&saved);
    assert!(!file.load().use_mac);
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
