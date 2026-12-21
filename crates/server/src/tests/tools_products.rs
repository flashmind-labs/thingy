use super::*;

fn requested(json: Value) -> Requested {
    serde_json::from_value(json).expect("test product is valid")
}

#[test]
fn rejects_links_that_are_not_public_pages() {
    for url in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://localhost/a",
        "https://127.0.0.1/a",
        "https://intranet/a",
        "shop.example/a",
    ] {
        let result = card(
            requested(json!({ "title": "Kettle", "url": url })),
            &mut Vec::new(),
        );
        assert!(result.is_err(), "{url}");
    }
}

#[test]
fn image_query_adds_store_only_when_not_in_title() {
    let with_store = card(
        requested(json!({
            "title": "Camiseta Sunrise Escape",
            "url": "https://www.thenorthface.com/es-es/p/tee",
            "store": "The North Face"
        })),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        image_query(&with_store),
        "The North Face Camiseta Sunrise Escape"
    );

    let already_named = card(
        requested(json!({
            "title": "The North Face Merino Wool Beanie",
            "url": "https://www.hardloop.es/producto/beanie",
            "store": "The North Face"
        })),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        image_query(&already_named),
        "The North Face Merino Wool Beanie"
    );
}
