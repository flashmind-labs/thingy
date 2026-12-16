use super::{
    Fence, ReplyBlock,
    blocks::LinkedCode,
    math::Formula,
    products::{Card, Products},
    safe_link,
};
use gpui_kit::{Hsla, base::text::Link, rgb};

fn fence<'a>(lang: &'a str, code: &'a str, closed: bool) -> Fence<'a> {
    Fence { lang, code, closed }
}

#[test]
fn a_formula_typesets_in_the_text_color() {
    let red = Into::<Hsla>::into(rgb(0xff0000));
    let inline = Formula::new(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", false)
        .image(red, 2.)
        .expect("typesets");
    assert!(inline.width > inline.height);
    assert!(inline.baseline > gpui_kit::px(0.) && inline.baseline < inline.height);

    let display = Formula::new(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", true)
        .image(red, 2.)
        .expect("typesets");
    assert!(display.height > inline.height);

    let svg = String::from_utf8_lossy(display.image.bytes()).into_owned();
    assert!(svg.contains("#ff0000"), "{svg}");
    assert!(!svg.contains("rgba(0,0,0,1)"), "{svg}");
}

#[test]
fn a_formula_that_does_not_parse_has_no_image() {
    assert!(
        Formula::new(r"\frac{1", false)
            .image(rgb(0).into(), 1.)
            .is_none()
    );
}

#[test]
fn a_row_of_products_parses_each() {
    let code = "{\"title\":\"Kettle\",\"url\":\"https://shop.example/k\",\"price\":\"€40\"}\n{\n  \"title\": \"Toaster\",\n  \"url\": \"https://shop.example/t\"\n}\n";
    let cards = Products
        .parse(&fence("product", code, true))
        .expect("a row");
    let titles: Vec<_> = cards
        .iter()
        .map(|card| match card {
            Card::Product(product) => product.title.as_str(),
            Card::Pending => "pending",
        })
        .collect();
    assert_eq!(titles, ["Kettle", "Toaster"]);
}

#[test]
fn a_bad_product_stays_code_unless_still_streaming() {
    assert!(
        Products
            .parse(&fence("product", "{\"title\": oops}", true))
            .is_none()
    );
    assert!(Products.parse(&fence("json", "{}", true)).is_none());

    let streaming = Products
        .parse(&fence(
            "product",
            "{\"title\":\"Kettle\",\"url\":\"https://shop.example/k\"}\n{\"title\":\"Ket",
            false,
        ))
        .expect("a row");
    assert!(matches!(
        streaming.as_slice(),
        [Card::Product(_), Card::Pending]
    ));
    assert!(matches!(
        Products.parse(&fence("product", "", false)).as_deref(),
        Some([Card::Pending])
    ));
}

#[test]
fn a_plain_block_of_one_address_links_it() {
    let url = "http://[2001:db8::1]:8791/desktop/index.html#board";
    assert_eq!(
        LinkedCode.parse(&fence("", &format!("{url}\n"), true)),
        Some(url.to_owned())
    );
    assert_eq!(LinkedCode.parse(&fence("sh", url, true)), None);
}

#[test]
fn only_web_and_mail_links_stay_links() {
    for url in ["https://a.com", "HTTP://a.com", "mailto:a@b.c"] {
        assert!(safe_link(&Link::new(url)).is_some(), "{url}");
    }
    for url in [
        "javascript:alert(1)",
        "file:///etc",
        "https://",
        "data:text/html,x",
    ] {
        assert!(safe_link(&Link::new(url)).is_none(), "{url}");
    }
}
