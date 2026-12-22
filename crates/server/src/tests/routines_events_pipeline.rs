use super::*;

#[test]
fn only_batches_that_waited_are_due() {
    let hub = Hub::default();
    let start = Instant::now();
    hub.mark_pending("alice", start);
    hub.mark_pending("bob", start + Duration::from_secs(50));
    // A later event does not push a waiting batch back.
    hub.mark_pending("alice", start + Duration::from_secs(80));
    let due = hub.due(start + Duration::from_secs(90), Duration::from_secs(90));
    assert_eq!(due, ["alice"]);
    assert!(
        hub.due(start + Duration::from_secs(91), Duration::from_secs(90))
            .is_empty()
    );
    assert_eq!(
        hub.due(start + Duration::from_secs(140), Duration::from_secs(90)),
        ["bob"]
    );
}
