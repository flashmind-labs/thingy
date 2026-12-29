use super::*;
use crate::voice::news::{self, RunNews};

#[test]
fn every_stream_asks_which_replies_can_hold_a_shared_chat() {
    let chat = Uuid::new_v4();
    let sent = Sent::text("hi".into(), None, None).request(chat);
    assert!(sent.expect("a request").read_shared);
    assert!(events_of("run".into(), 0).read_shared);

    let live = LiveAsk {
        message: "hi".into(),
        source: LiveSource::Screen,
        frames: Vec::new(),
        spoken: true,
    };
    assert!(live.request(chat).read_shared);

    // The name the windows listen for.
    let told = serde_json::to_value(BarEvent::ReadShared).expect("an event");
    assert_eq!(told, serde_json::json!({ "kind": "read_shared" }));
}

#[tokio::test]
async fn live_mode_hears_that_a_reply_can_hold_a_shared_chat() {
    let (teller, mut heard) = news::channel();
    Listener::read_shared(&teller);
    assert_eq!(heard.recv().await, Some(RunNews::ReadShared));
}
