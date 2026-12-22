use super::*;
use thingy_desktop_core::{chat::alerts::AlertView, state::LinkState};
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
fn the_windows_hear_that_a_chats_tool_details_arrived() {
    assert_eq!(
        heard(CoreEvent::ChatDetails(Uuid::from_u128(1))),
        (
            To::Every,
            "chat-details",
            r#""00000000-0000-0000-0000-000000000001""#.into()
        )
    );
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
