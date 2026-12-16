use super::*;

#[test]
fn web_addresses_without_a_scheme_open_as_web_pages() {
    assert_eq!(
        open_target("github.com/notifications"),
        "https://github.com/notifications"
    );
    assert_eq!(open_target("www.example.org"), "https://www.example.org");
    assert_eq!(open_target(" github.com "), "https://github.com");
    assert_eq!(
        open_target("https://github.com/notifications"),
        "https://github.com/notifications"
    );
}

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

#[test]
fn only_chrome_reads_run_alongside_other_calls() {
    let alongside: Vec<MacTool> = MacTool::ALL
        .into_iter()
        .filter(|kind| kind.runs_alongside())
        .collect();
    assert_eq!(
        alongside,
        [
            MacTool::ChromeTabs,
            MacTool::ChromeRead,
            MacTool::ChromeFind
        ]
    );
}
