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

#[test]
fn forgetting_an_entry_leaves_siblings_and_cleans_up_empty_sessions() {
    let mut delivered = Delivered::default();
    let first = delivered.record("chat-a", "one");
    let second = delivered.record("chat-a", "two");

    assert_eq!(delivered.forget("chat-a", first), Some("one"));
    assert_eq!(delivered.forget("chat-a", first), None);
    assert_eq!(delivered.take_session("chat-a"), vec!["two"]);
    assert_eq!(delivered.forget("chat-a", second), None);
}

#[test]
fn taking_a_matching_item_removes_it_from_its_session() {
    let mut delivered = Delivered::default();
    delivered.record("chat-a", 10);
    delivered.record("chat-b", 20);
    delivered.record("chat-b", 30);

    assert_eq!(delivered.take_matching(|item| *item == 20), Some(20));
    assert_eq!(delivered.take_matching(|item| *item == 20), None);
    assert_eq!(delivered.take_session("chat-b"), vec![30]);
    assert_eq!(delivered.take_session("chat-a"), vec![10]);
}
