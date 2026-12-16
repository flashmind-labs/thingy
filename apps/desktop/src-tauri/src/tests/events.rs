use super::*;
use thingy_desktop_core::{
    state::LinkState,
    voice::{LiveEvent, NoticeCard},
};

fn heard(event: CoreEvent) -> (To, &'static str, String) {
    let message = message(event);
    (message.to, message.name, message.payload.to_string())
}

#[test]
fn the_windows_hear_the_names_and_payloads_they_always_did() {
    assert_eq!(
        heard(CoreEvent::LinkState(LinkState::Revoked)),
        (To::Every, "link-state", r#""revoked""#.into())
    );
    assert_eq!(
        heard(CoreEvent::SignedOut(true)),
        (To::Every, "signed-out", "true".into())
    );
    assert_eq!(
        heard(CoreEvent::AssistantConnected(false)),
        (To::Every, "assistant-connected", "false".into())
    );
    assert_eq!(
        heard(CoreEvent::AssistantFailed("no route".into())),
        (To::Every, "assistant-failed", r#""no route""#.into())
    );
}

#[test]
fn only_the_bar_hears_a_failed_sign_in() {
    assert_eq!(
        heard(CoreEvent::LoginFailed("expired".into())),
        (To::Only(&["bar"]), "login-failed", r#""expired""#.into())
    );
}

#[test]
fn the_bar_and_the_avatar_hear_live_mode() {
    assert_eq!(
        heard(CoreEvent::Live(Box::new(LiveEvent::Level { level: 0.5 }))),
        (
            To::Only(&["bar", "avatar"]),
            "live",
            r#"{"kind":"level","level":0.5}"#.into()
        )
    );
}

#[test]
fn only_the_avatar_hears_its_notice_card() {
    let card = NoticeCard {
        id: 3,
        title: "Inbox".into(),
        snippet: "Two emails".into(),
    };
    assert_eq!(
        heard(CoreEvent::NoticeCard(Some(card))),
        (
            To::Only(&["avatar"]),
            "notice-card",
            r#"{"id":3,"snippet":"Two emails","title":"Inbox"}"#.into()
        )
    );
    assert_eq!(
        heard(CoreEvent::NoticeCard(None)),
        (To::Only(&["avatar"]), "notice-card", "null".into())
    );
}
