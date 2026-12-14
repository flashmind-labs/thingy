use super::*;

#[test]
fn only_a_whole_mention_calls_thingy() {
    assert!(mentions_thingy("@thingy where should we eat?"));
    assert!(mentions_thingy("what do you think @Thingy?"));
    assert!(mentions_thingy("hey @THINGY"));
    assert!(!mentions_thingy("thingy me later"));
    assert!(!mentions_thingy("@thingyer is a phone"));
}
