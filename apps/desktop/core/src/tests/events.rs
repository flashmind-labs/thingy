use super::*;

#[test]
fn sending_with_nobody_listening_is_fine() {
    Events::new().send(CoreEvent::SignedOut(true));
}

#[test]
fn every_listener_hears_what_is_sent_in_order() {
    let events = Events::new();
    let mut first = events.subscribe();
    let mut second = events.clone().subscribe();
    events.send(CoreEvent::SignedOut(false));
    events.send(CoreEvent::LinkState(LinkState::Linked));

    for listener in [&mut first, &mut second] {
        assert_eq!(listener.try_recv(), Ok(CoreEvent::SignedOut(false)));
        assert_eq!(
            listener.try_recv(),
            Ok(CoreEvent::LinkState(LinkState::Linked))
        );
    }
}
