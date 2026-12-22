use super::*;

#[test]
fn snippets_are_cut_around_the_match() {
    let text = format!("{} Kimpton {}", "a ".repeat(50), "b ".repeat(80));
    let at = find_ignoring_case(&text, "kimpton").unwrap();
    assert_eq!(&text[at.clone()], "Kimpton");
    let snippet = snippet(&text, at);
    assert!(snippet.starts_with("...a a"));
    assert!(snippet.ends_with("b b..."));
    assert!(snippet.contains("Kimpton"));
    assert_eq!(find_ignoring_case("ÉCOLE", "école"), Some(0..6));
    assert_eq!(match_snippet("no match", "boiler"), None);
}
