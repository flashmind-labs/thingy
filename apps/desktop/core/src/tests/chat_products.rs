use super::*;

#[test]
fn needs_a_title_and_a_web_link() {
    assert!(Product::parse(r#"{"title":"Kettle","url":"https://shop.example/k"}"#).is_some());
    assert!(Product::parse(r#"{"title":"Kettle"}"#).is_none());
    assert!(Product::parse(r#"{"title":"Kettle","url":"javascript:alert(1)"}"#).is_none());
    assert!(Product::parse(r#"{"title":"Kettle","url":"https://shop.example/k""#).is_none());
}

#[test]
fn shown_builds_a_row_from_the_tool_result() {
    let output = r#"{"action":"show_products","products":[
            {"title":"Dreame <Z30>","url":"https://shop.example/item","store":"shop.example","price":249,"was":329,"currency":"EUR","image":"https://shop.example/img.jpg","rating":4.6,"reviews":1204,"note":"Quietest \"one\""},
            {"title":"Kettle","url":"https://other.example/k","store":"other.example"},
            {"title":"Bad","url":"javascript:alert(1)","store":"x"},
            {"title":"","url":"https://shop.example/e","store":"x"},
            {"url":"https://shop.example/no-title"},
            "not an object"
        ],"dropped":["x"]}"#;
    let cards = shown(output).expect("two valid entries");
    assert_eq!(cards.len(), 2);
    assert_eq!(
        cards[0],
        ProductCard {
            title: "Dreame <Z30>".into(),
            url: "https://shop.example/item".into(),
            store: "shop.example".into(),
            image: Some("https://shop.example/img.jpg".into()),
            price: Some("\u{20ac}249".into()),
            was: Some("\u{20ac}329".into()),
            meta: Some("4.6 \u{2605} (1,204) \u{b7} Quietest \"one\"".into()),
            label: "Dreame <Z30>, \u{20ac}249, opens shop.example".into(),
        }
    );
    assert_eq!(cards[1].store, "other.example");
    assert_eq!(cards[1].price, None);
    assert_eq!(cards[1].meta, None);

    assert!(shown(r#"{"products":[]}"#).is_none());
    assert!(shown(r#"{"products":[{"title":"Bad","url":"ftp://x"}]}"#).is_none());
    assert!(shown("failed").is_none());
}
