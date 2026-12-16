use super::*;
use thingy_desktop_core::{
    chat::alerts::AlertView,
    state::LinkState,
    voice::{LiveEvent, NoticeCard},
};
use uuid::Uuid;

fn heard(event: CoreEvent) -> (To, &'static str, String) {
    let message = message(event).expect("the webviews hear it");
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

#[test]
fn chat_changes_go_out_as_they_did() {
    let id = Uuid::from_u128(7);
    assert_eq!(
        heard(CoreEvent::SessionsChanged(Some(id))),
        (To::Every, "sessions-changed", format!(r#""{id}""#))
    );
    assert_eq!(
        heard(CoreEvent::SessionsChanged(None)),
        (To::Every, "sessions-changed", r#""""#.into())
    );
    assert_eq!(
        heard(CoreEvent::GroupChanged(id)),
        (To::Every, "group-changed", format!(r#""{id}""#))
    );
}

#[test]
fn the_alerts_go_out_as_the_bell_reads_them() {
    let alert = AlertView {
        session_id: Uuid::from_u128(1),
        title: "Arrived".into(),
        source: "Places".into(),
        text: "You are there.".into(),
        read: false,
        at: 5,
    };
    assert_eq!(
        heard(CoreEvent::Alerts(Some(vec![alert]))),
        (
            To::Every,
            "alerts",
            r#"[{"at":5,"read":false,"session_id":"00000000-0000-0000-0000-000000000001","source":"Places","text":"You are there.","title":"Arrived"}]"#
                .into()
        )
    );
    assert_eq!(
        heard(CoreEvent::Alerts(None)),
        (To::Every, "alerts", "null".into())
    );
}

#[test]
fn a_sync_of_the_chats_is_for_the_app_alone() {
    assert_eq!(message(CoreEvent::ChatsSynced), None);
}

#[test]
fn app_sign_ins_go_to_the_bar_as_they_did() {
    assert_eq!(
        heard(CoreEvent::AppConnected("fastmail".into())),
        (
            To::Only(&[bar::LABEL]),
            "app-connected",
            r#""fastmail""#.into()
        )
    );
    assert_eq!(
        heard(CoreEvent::McpSignedIn(None)),
        (To::Only(&[bar::LABEL]), "mcp-signed-in", "null".into())
    );
    assert_eq!(
        heard(CoreEvent::McpSignedIn(Some("refused".into()))),
        (
            To::Only(&[bar::LABEL]),
            "mcp-signed-in",
            r#""refused""#.into()
        )
    );
}

/// The palette's page reads the index again on this, as it did when the
/// event came with `()`.
#[test]
fn a_changed_palette_tells_every_window_with_null() {
    assert_eq!(
        heard(CoreEvent::PaletteChanged),
        (To::Every, "palette-changed", "null".into())
    );
}
