use super::*;

fn requested(json: Value) -> Requested {
    serde_json::from_value(json).expect("test card is valid")
}

#[test]
fn rejects_bad_kinds_products_and_links() {
    for (kind, url) in [
        ("two words", "https://a.example/"),
        ("", "https://a.example/"),
        ("product", "https://a.example/"),
        ("place", "javascript:alert(1)"),
        ("place", "https://localhost/a"),
    ] {
        let result = card(
            requested(json!({ "kind": kind, "title": "Thing", "url": url })),
            &mut Vec::new(),
        );
        assert!(result.is_err(), "{kind} {url}");
    }
}
