use super::*;

#[test]
fn apps_and_bundle_ids_open_as_apps() {
    assert_eq!(open_target("Safari"), "Safari");
    assert_eq!(open_target("Google Chrome"), "Google Chrome");
    assert_eq!(open_target("com.apple.Notes"), "com.apple.Notes");
    assert_eq!(open_target("io.example.app"), "io.example.app");
}

#[test]
fn open_asks_the_mac_for_the_full_address() {
    let request = request(
        MacTool::Open,
        &json!({ "target": "github.com/notifications" }),
    );

    assert!(matches!(
        request,
        Ok(Request::Open { target }) if target == "https://github.com/notifications"
    ));
}
