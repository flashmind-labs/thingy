//! What a share link starts with, and the page behind it on the sender's own server.

use super::{
    Harness, Then, asked,
    asks::field,
    cards::{ALLOW, DENY, within},
    commands::chats,
};
use serde_json::json;

#[tokio::test]
async fn the_assistant_changes_the_address_of_links_only_after_a_yes() {
    let h = Harness::new().await;
    let own = h.chat_of(vec![asked("hi")]).await;
    let [shared, reads] = chats(&h).await;

    for (at, (chat, first)) in [shared, reads, (own, Vec::new())].into_iter().enumerate() {
        let before = h.app.public_url();
        let url = format!("https://new-{at}.example.com");
        let set = within("webhook_set_public_url", json!({ "url": url }));
        let mut calls: Vec<&str> = first.iter().map(String::as_str).collect();
        calls.extend([set.as_str(), set.as_str()]);
        h.model.script(&calls, Then::Reply);
        h.say(chat, "do it").await;

        let (query, card) = h.card(chat).await.expect("a card");
        assert_eq!(field(&card, "Public URL"), Some(url.as_str()));
        h.answer_card(chat, &query, DENY).await;
        assert_eq!(h.app.public_url(), before);

        let (query, _) = h.card(chat).await.expect("a card for the next");
        h.answer_card(chat, &query, ALLOW).await;
        assert_eq!(h.app.public_url(), Some(url));
    }
}
