use super::*;

#[test]
fn only_pictures_count_as_icons() {
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";

    assert!(is_image(Some("application/octet-stream"), png));
    assert!(is_image(Some("image/svg+xml; charset=utf-8"), b"<svg/>"));
    assert!(!is_image(
        Some("text/html"),
        b"<!doctype html><title>Hi</title>"
    ));
    // A browser does not draw an SVG served as text.
    assert!(!is_image(Some("text/plain"), b"<svg/>"));
}

#[tokio::test]
async fn an_icon_must_be_https_and_public() {
    for url in [
        "http://example.com/a.png",
        "https://u:p@example.com/a.png",
        "a.png",
    ] {
        assert!(
            matches!(check(url).await, Err(IconError::NotHttps)),
            "{url}"
        );
    }

    assert!(matches!(
        check("https://127.0.0.1/a.png").await,
        Err(IconError::Unreachable(_))
    ));
}

#[tokio::test]
async fn an_icon_on_the_users_network_counts_as_shown() {
    assert!(shows("https://192.168.1.10/icon.png").await);
    assert!(!shows("http://192.168.1.10/icon.png").await);
}
