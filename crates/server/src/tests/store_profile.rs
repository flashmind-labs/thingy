use super::*;
use crate::store::TestDb;

#[tokio::test]
async fn a_started_read_is_remembered_and_reset_forgets_it() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    assert_eq!(
        store.profile_read(&alice, "gmail").await.unwrap(),
        ProfileRead::default()
    );

    store.start_profile_read(&alice, "gmail").await.unwrap();
    let read = store.profile_read(&alice, "gmail").await.unwrap();
    assert!(read.attempted_at.is_some());
    assert!(!read.finished);

    // Saving a year keeps when the read started.
    store
        .add_profile_notes(&alice, "gmail", &[], Some(Utc::now()))
        .await
        .unwrap();
    let saved = store.profile_read(&alice, "gmail").await.unwrap();
    assert_eq!(saved.attempted_at, read.attempted_at);

    store.reset_profile_read(&alice, "gmail").await.unwrap();
    assert_eq!(
        store.profile_read(&alice, "gmail").await.unwrap(),
        ProfileRead::default()
    );
}

#[tokio::test]
async fn condensed_notes_are_left_out_of_the_next_condensing() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let note = |text: &str| ProfileNote {
        date: None,
        text: text.to_owned(),
    };
    store
        .add_profile_notes(&alice, "gmail", &[note("Lives in Lisbon.")], None)
        .await
        .unwrap();
    let first = store.profile_notes(&alice).await.unwrap();
    assert_eq!(first.len(), 1);

    store
        .add_profile_notes(&alice, "fastmail", &[note("Runs on Sundays.")], None)
        .await
        .unwrap();
    store
        .condensed_profile_notes(&alice, &[first[0].id])
        .await
        .unwrap();
    let left = store.profile_notes(&alice).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].note.text, "Runs on Sundays.");
}
