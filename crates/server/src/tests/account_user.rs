use super::*;
use crate::apps::feeds::mail::Mailbox;
use crate::store::TestDb;

#[tokio::test]
async fn a_claimed_feed_cannot_be_claimed_again_until_released() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    let claim = user.claim_feed(Feed::Slack).expect("feed is free");
    assert!(user.claim_feed(Feed::Slack).is_none());
    assert!(user.claim_feed(Feed::Mail(Mailbox::Gmail)).is_some());
    assert!(user.claim_feed(Feed::Slack).is_none());
    drop(claim);
    assert!(user.claim_feed(Feed::Slack).is_some());
}
