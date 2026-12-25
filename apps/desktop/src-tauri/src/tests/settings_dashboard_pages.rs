use super::*;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn a_page_loads_once_and_only_from_its_own_address() {
    let frames = Frames::default();
    let page = url(&frames.open(Page::Dashboard("board".into())));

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
    let page = url(&frames.open(Page::Dashboard("board".into())));
    frames.claim(&page);
    let (key, file) = split(page.path()).unwrap();

    assert_eq!(file, INDEX);
    assert_eq!(frames.page(key), Some(Page::Dashboard("board".into())));
    assert_eq!(frames.page(Uuid::new_v4()), None);
}

#[test]
fn old_frames_are_forgotten() {
    let frames = Frames::default();
    let first = url(&frames.open(Page::Dashboard("first".into())));

    for _ in 0..KEPT_FRAMES {
        frames.open(Page::Dashboard("later".into()));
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

#[tokio::test]
async fn a_file_answers_as_the_page_and_nothing_else() {
    let dir = std::env::temp_dir().join(format!("thingy-page-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("report.html");
    std::fs::write(&path, "<p>\u{e9}</p>").unwrap();

    let page = html_file(&path, INDEX).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.body(), "<p>\u{e9}</p>".as_bytes());
    assert_eq!(
        page.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert!(page.headers().contains_key(header::CONTENT_SECURITY_POLICY));

    for other in ["report.html", "../report.html", BRIDGE] {
        assert_eq!(
            html_file(&path, other).await.status(),
            StatusCode::NOT_FOUND
        );
    }

    // An older encoding is the page's to name.
    std::fs::write(&path, b"<p>\xe9</p>").unwrap();
    assert_eq!(
        html_file(&path, INDEX).await.headers()[header::CONTENT_TYPE],
        "text/html"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
