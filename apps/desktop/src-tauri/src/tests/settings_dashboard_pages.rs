use super::*;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn a_page_loads_once_and_only_from_its_own_address() {
    let frames = Frames::default();
    let page = url(&frames.open("board".into()));

    for other in [
        page.as_str().replace(INDEX, "other.html"),
        page.as_str().replace("localhost", "example.com"),
        page.as_str().replace(SCHEME, "https"),
        format!("{SCHEME}://localhost/{}/{INDEX}", Uuid::new_v4()),
        format!("{SCHEME}://localhost/{INDEX}"),
    ] {
        assert!(!frames.claim(&url(&other)), "{other}");
    }

    assert!(frames.claim(&page));
    // A link or a script that sends the window there later is refused.
    assert!(!frames.claim(&page));
    assert!(!frames.claim(&url(&format!("{page}#top"))));
}

#[test]
fn a_loaded_page_keeps_reading_its_files() {
    let frames = Frames::default();
    let page = url(&frames.open("board".into()));
    frames.claim(&page);
    let (key, file) = split(page.path()).unwrap();

    assert_eq!(file, INDEX);
    assert_eq!(frames.dashboard(key).as_deref(), Some("board"));
    assert_eq!(frames.dashboard(Uuid::new_v4()), None);
}

#[test]
fn old_frames_are_forgotten() {
    let frames = Frames::default();
    let first = url(&frames.open("first".into()));

    for _ in 0..KEPT_FRAMES {
        frames.open("later".into());
    }

    assert!(!frames.claim(&first));
}

#[test]
fn files_carry_their_type_and_the_page_policy() {
    let page = found("index.html", b"<p>".to_vec());
    assert_eq!(
        page.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    let policy = page.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(!policy.contains("ipc:") && !policy.contains("tauri:"));

    let script = found("js/app.js", Vec::new());
    assert_eq!(
        script.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
}
