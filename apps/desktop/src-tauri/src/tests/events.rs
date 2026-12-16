use super::*;
use thingy_desktop_core::state::LinkState;

fn heard(event: CoreEvent) -> (Option<&'static str>, &'static str, String) {
    let message = message(event);
    (message.window, message.name, message.payload.to_string())
}

#[test]
fn the_windows_hear_the_names_and_payloads_they_always_did() {
    assert_eq!(
        heard(CoreEvent::LinkState(LinkState::Revoked)),
        (None, "link-state", r#""revoked""#.into())
    );
    assert_eq!(
        heard(CoreEvent::SignedOut(true)),
        (None, "signed-out", "true".into())
    );
    assert_eq!(
        heard(CoreEvent::AssistantConnected(false)),
        (None, "assistant-connected", "false".into())
    );
    assert_eq!(
        heard(CoreEvent::AssistantFailed("no route".into())),
        (None, "assistant-failed", r#""no route""#.into())
    );
}

#[test]
fn only_the_bar_hears_a_failed_sign_in() {
    assert_eq!(
        heard(CoreEvent::LoginFailed("expired".into())),
        (Some("bar"), "login-failed", r#""expired""#.into())
    );
}
