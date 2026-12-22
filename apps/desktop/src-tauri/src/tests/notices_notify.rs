use super::Delivered;

#[test]
fn taking_a_session_returns_only_its_entries_once() {
    let mut delivered = Delivered::default();
    delivered.record("chat-a", 1);
    delivered.record("chat-a", 2);
    delivered.record("chat-b", 3);

    assert_eq!(delivered.take_session("chat-a"), vec![1, 2]);
    assert!(delivered.take_session("chat-a").is_empty());
    assert_eq!(delivered.take_session("chat-b"), vec![3]);
}
