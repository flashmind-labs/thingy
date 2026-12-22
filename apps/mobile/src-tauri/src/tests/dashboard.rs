use super::{PageRequest, is_file_path};

#[test]
fn takes_the_four_requests_of_thingy_js() {
    assert_eq!(
        PageRequest::parse(r#"{"kind":"thingy-ready"}"#),
        Some(PageRequest::Ready {})
    );
    assert_eq!(
        PageRequest::parse(r#"{"kind":"thingy-data","call":1,"name":"prices"}"#),
        Some(PageRequest::Data {
            call: 1,
            name: "prices".into()
        })
    );
    assert!(
        PageRequest::parse(r#"{"kind":"thingy-json","call":2,"url":"https://example.com/a"}"#)
            .is_some()
    );
    assert!(PageRequest::parse(r#"{"kind":"thingy-open","url":"HTTP://example.com"}"#).is_some());
}

#[test]
fn refuses_anything_else() {
    for message in [
        "",
        "null",
        r#"{"kind":"thingy-answer","call":1}"#,
        r#"{"kind":"thingy-data","call":1}"#,
        r#"{"kind":"thingy-data","call":1,"name":""}"#,
        r#"{"kind":"thingy-data","call":-1,"name":"a"}"#,
        r#"{"kind":"thingy-data","call":1,"name":"a","id":"other"}"#,
        r#"{"kind":"thingy-open","url":"intent://scan/#Intent;end"}"#,
        r#"{"kind":"thingy-open","url":"javascript:alert(1)"}"#,
        r#"{"kind":"thingy-open","url":"file:///data/data/x"}"#,
        r#"{"kind":"thingy-json","call":1,"url":"content://contacts"}"#,
    ] {
        assert_eq!(PageRequest::parse(message), None, "{message}");
    }

    let long = format!(
        r#"{{"kind":"thingy-open","url":"https://example.com/{}"}}"#,
        "a".repeat(9000)
    );
    assert_eq!(PageRequest::parse(&long), None);
}

#[test]
fn files_stay_in_the_folder() {
    for path in ["index.html", "img/a b.png", "a..b.js"] {
        assert!(is_file_path(path), "{path}");
    }

    for path in [
        "",
        "/etc/hosts",
        "../x",
        "a/../../x",
        "a//b",
        "./a",
        "a\\b",
        "dir/",
    ] {
        assert!(!is_file_path(path), "{path}");
    }
}
