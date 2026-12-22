use super::*;

#[test]
fn parses_matches_and_drops_bots() {
    let channel = json!({"id": "D1", "name": "U2", "is_im": true, "is_mpim": false});
    let result = json!({"matches": [
        {"channel": channel, "user": "U2", "username": "sam", "ts": "1790000000.000100", "text": "hi"},
        {"channel": channel, "user": null, "username": "alerts", "ts": "1790000001.000000", "text": "up"},
    ]});
    let messages = parse_matches(&result);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].direct);
    assert_eq!(messages[0].id, "D1:1790000000.000100");
    assert_eq!(messages[0].handle, "sam");
}
