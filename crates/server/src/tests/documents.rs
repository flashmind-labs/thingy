use super::*;
use lopdf::{
    Object, Stream,
    content::{Content, Operation},
    dictionary,
};

/// A PDF with one page per string, an empty string giving a page with no text.
pub(crate) fn pdf(pages: &[&str]) -> Vec<u8> {
    let mut doc = lopdf::Document::with_version("1.5");
    let tree = doc.new_object_id();
    let font = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" },
    );
    let kids: Vec<Object> = pages
        .iter()
        .map(|text| {
            let content = Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 12.into()]),
                    Operation::new("Td", vec![50.into(), 700.into()]),
                    Operation::new("Tj", vec![Object::string_literal(*text)]),
                    Operation::new("ET", vec![]),
                ],
            };
            let content = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
            doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => tree,
                "Contents" => content,
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            })
            .into()
        })
        .collect();
    let count = i64::try_from(kids.len()).unwrap();
    doc.objects.insert(
        tree,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);

    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn a_pdf_is_read_and_split_page_by_page() {
    let data = pdf(&["rent is due monthly", "", "the deposit is returned"]);
    let kind = Kind::of(&data).unwrap();

    let pages = kind.pages(&data).unwrap();
    assert_eq!(kind, Kind::Pdf);
    assert_eq!(
        pages,
        ["rent is due monthly", "", "the deposit is returned"]
    );

    let third = pdf_page(&data, 3).unwrap();
    assert_eq!(
        Kind::Pdf.pages(&third).unwrap(),
        ["the deposit is returned"]
    );
    assert!(pdf_page(&data, 4).is_err());
}

#[test]
fn a_long_text_is_cut_into_pieces_and_other_files_are_refused() {
    let text = "word ".repeat(2000);

    let pieces = Kind::Text.pages(text.as_bytes()).unwrap();
    assert!(pieces.len() > 1);
    assert!(pieces.iter().all(|piece| piece.chars().count() <= PIECE));

    assert!(Kind::of(b"PK\x03\x04\0\0").is_err());
    assert!(Kind::Text.pages(b"  ").is_err());
}
