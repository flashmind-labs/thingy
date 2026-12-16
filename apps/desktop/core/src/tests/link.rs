use super::{SITE_URL, site_url};

#[test]
fn the_real_site_is_used_unless_another_is_named() {
    assert_eq!(site_url(None).unwrap().as_str(), format!("{SITE_URL}/"));
    assert_eq!(
        site_url(Some("  ")).unwrap().as_str(),
        format!("{SITE_URL}/")
    );
    assert_eq!(
        site_url(Some(" http://127.0.0.1:3000 ")).unwrap().as_str(),
        "http://127.0.0.1:3000/"
    );
}

#[test]
fn a_site_that_is_not_a_url_is_refused() {
    let e = site_url(Some("not a url")).unwrap_err().to_string();
    assert!(e.starts_with("THINGY_SITE_URL is not a URL"), "{e}");
}
