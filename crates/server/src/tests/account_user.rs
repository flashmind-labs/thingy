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

#[tokio::test]
async fn actions_are_kept_newest_first_per_user() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = User::for_test(store.clone(), "alice");
    let bob = User::for_test(store, "bob");
    alice
        .record_actions(&["Gmail: send email".into()])
        .await
        .unwrap();
    alice
        .record_actions(&["Calendar: create event".into()])
        .await
        .unwrap();
    let done = alice.recent_actions(10).await.unwrap();
    let done: Vec<&str> = done.iter().map(|row| row.description.as_str()).collect();
    assert_eq!(done, ["Calendar: create event", "Gmail: send email"]);
    assert!(bob.recent_actions(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn picked_languages_win_over_the_memory_until_set_back_to_automatic() {
    use crate::{protocol::MemorySource, store::Fact, voice::stt::Languages};
    use whatlang::Lang;

    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store, "alice");
    user.add_memory(Fact {
        content: "Speaks Spanish, English, Dutch and Catalan.",
        category: None,
        source: MemorySource::User {},
        valid: None,
        origin: None,
        scope: None,
        at: None,
        kind: None,
        refs: Vec::new(),
    })
    .await
    .unwrap();

    // Automatic: the memory says.
    let heard = user.heard_languages().await.unwrap();
    assert_eq!(heard.all(), [Lang::Spa, Lang::Eng, Lang::Nld, Lang::Cat]);
    let shown = user.speaking_languages().await.unwrap();
    assert!(shown.languages.is_empty());
    let automatic: Vec<&str> = shown.automatic.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(automatic, ["Spanish", "English", "Dutch", "Catalan"]);
    assert_eq!(shown.automatic[0].code, "spa");
    assert_eq!(shown.choices[0].code, "eng");
    assert_eq!(shown.choices[0].name, "English");

    // English only: transcription hears it alone, and the model is told.
    let english = Languages::try_from(["eng"].as_slice()).unwrap();
    user.set_speaking_languages(&english).await.unwrap();
    assert_eq!(user.heard_languages().await.unwrap().all(), [Lang::Eng]);
    assert_eq!(
        user.spoken_languages().await.unwrap().as_deref(),
        Some("Speaks only English (their setting).")
    );
    let shown = user.speaking_languages().await.unwrap();
    assert_eq!(shown.languages, ["eng"]);
    assert_eq!(shown.automatic.len(), 4);

    let three = Languages::try_from(["eng", "spa", "cat"].as_slice()).unwrap();
    user.set_speaking_languages(&three).await.unwrap();
    assert_eq!(
        user.spoken_languages().await.unwrap().as_deref(),
        Some("Speaks only English, Spanish and Catalan (their setting).")
    );

    user.set_speaking_languages(&Languages::default())
        .await
        .unwrap();
    assert_eq!(heard, user.heard_languages().await.unwrap());
    assert_eq!(
        user.spoken_languages().await.unwrap().as_deref(),
        Some("Speaks Spanish, English, Dutch and Catalan.")
    );
}
