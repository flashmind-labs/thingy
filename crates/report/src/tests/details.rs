use super::*;

#[test]
fn details_blank_secrets_and_stay_short() {
    let shown = detail("token=abcdef0123456789abcdef").expect("redacted");
    assert!(!shown.contains("abcdef0123456789"), "{shown}");
    assert!(shown.contains("[redacted]"));

    let shown = detail(&"é".repeat(DETAIL_MAX)).expect("redacted");
    assert!(shown.len() <= DETAIL_MAX);
    assert!(shown.chars().all(|c| c == 'é'));
}

#[test]
fn arguments_stay_json_with_their_secrets_blanked() {
    let shown = arguments_detail(
        r#"{"query":"tea","password":"hunter2hunter2","nested":{"note":"Bearer abcdefghijklmnop"},"n":3}"#,
    )
    .expect("redacted");
    let value: Value = serde_json::from_str(&shown).expect("still JSON");
    assert_eq!(value["query"], "tea");
    assert_eq!(value["password"], "[redacted]");
    assert!(!shown.contains("abcdefghijklmnop"), "{shown}");
    assert_eq!(value["n"], 3);
    assert_eq!(
        arguments_detail(r#"{"query":"#).expect("redacted"),
        r#"{"query":"#
    );
}
