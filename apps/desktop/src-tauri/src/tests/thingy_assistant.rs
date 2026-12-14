use super::*;
use iroh::SecretKey;

#[test]
fn the_website_is_opened_with_this_apps_key() {
    let key = SecretKey::generate().public();
    let url = create_url(SITE_URL, key).expect("a link");
    assert_eq!(
        url.as_str(),
        format!("https://thingy.flashmind.com/?key={key}")
    );
    assert_eq!(key.to_string().len(), 64);

    let url = create_url(" http://127.0.0.1:8080/start ", key).expect("a link");
    assert_eq!(
        url.as_str(),
        format!("http://127.0.0.1:8080/start?key={key}")
    );
}

#[test]
fn a_site_that_is_no_url_is_an_error() {
    let key = SecretKey::generate().public();
    assert!(matches!(
        create_url("not a site", key),
        Err(DesktopError::BadRequest(_))
    ));
}
