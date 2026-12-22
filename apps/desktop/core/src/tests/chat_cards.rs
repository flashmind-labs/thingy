use super::*;

#[test]
fn a_place_opens_in_maps_with_its_hours_and_distance() {
    let output = r#"{"action":"show_cards","cards":[
            {"kind":"place","title":"La <Pubilla>","url":"https://lapubilla.example/","site":"lapubilla.example",
             "subtitle":"Catalan","facts":["€€"],"rating":4.6,"reviews":2310,"note":"Closest",
             "place":{"address":"Plaça de la Llibertat 23","latitude":41.4,"longitude":2.15,"distance_m":648,"hours":"Open until 23:00","open_now":true}},
            {"kind":"place","title":"Bad","url":"javascript:alert(1)","site":"x"},
            "not an object"
        ],"dropped":[]}"#;
    let row = shown(output).expect("one valid card");
    assert_eq!(row.matches(r#"<a class="drec""#).count(), 1, "{row}");
    assert!(row.contains("La &lt;Pubilla&gt;"), "{row}");
    assert!(
        row.contains("https://maps.apple.com/?q=La+%3CPubilla%3E"),
        "{row}"
    );
    assert!(row.contains("&amp;ll=41.4%2C2.15"), "{row}");
    assert!(row.contains("<i>€€</i><i>650 m</i>"), "{row}");
    assert!(
        row.contains(r#"drec-status place open">Open until 23:00"#),
        "{row}"
    );
    assert!(
        row.contains("4.6 &#9733; (2,310) &middot; Closest"),
        "{row}"
    );
    assert!(!row.contains("javascript"), "{row}");
}
