#[test]
fn every_op_is_routed_once() {
    super::router().check().unwrap();
}

#[test]
fn only_a_stream_that_asked_carries_what_older_apps_cannot_read() {
    use super::runs::Progress;
    use crate::protocol::RunEvent;

    let compacting = RunEvent::Compacting {};
    let compacted = RunEvent::Compacted {};
    let text = RunEvent::TextDelta { delta: "Hi".into() };

    assert!(Progress::from(true).sends(&compacting));
    assert!(Progress::from(true).sends(&compacted));
    assert!(!Progress::from(false).sends(&compacting));
    assert!(!Progress::from(false).sends(&compacted));
    assert!(Progress::from(false).sends(&text));
}
