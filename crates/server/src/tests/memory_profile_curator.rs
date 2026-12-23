use super::*;
use crate::store::{Fact, TestDb};

#[tokio::test]
async fn the_sweep_curates_only_after_a_change() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let user = User::for_test(store.clone(), "alice");
    let id = user
        .add_memory(Fact {
            content: "Lives in Porto",
            category: None,
            source: crate::protocol::MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        })
        .await
        .unwrap();
    assert!(needs_curation(&user).await.unwrap());

    // Curated a week ago, with the memory older than that: nothing to do.
    user.mark_profile_curated(1, 0, &[], None).await.unwrap();
    sqlx::query("UPDATE profile_curation SET curated_at = now() - interval '7 days'")
        .execute(store.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE memory_meta SET value = '2000-01-01 00:00:00' WHERE key = 'updated'")
        .execute(store.pool())
        .await
        .unwrap();
    assert!(!needs_curation(&user).await.unwrap());

    // An edit keeps the count.
    assert!(user.edit_memory(&id, "Lives in Lisbon").await.unwrap());
    assert!(needs_curation(&user).await.unwrap());
}

#[test]
fn a_few_changes_wait_and_a_failure_waits_for_a_change() {
    let now = Utc::now();
    let ago = |hours: i64| now - TimeDelta::hours(hours);
    let state = |curated: i64| ProfileCurationState {
        curated_at: Some(ago(curated)),
        memory_count: 10,
        observation_count: 4,
        ..ProfileCurationState::default()
    };
    // `edited` of ten memories changed an hour ago, the rest long before.
    let memories = |edited: usize| -> Vec<Option<DateTime<Utc>>> {
        (0..10)
            .map(|n| Some(ago(if n < edited { 1 } else { 1000 })))
            .collect()
    };

    assert!(!due(&state(24), &memories(4), 4, now));
    assert!(due(&state(24), &memories(5), 4, now));
    assert!(due(&state(24 * 7), &memories(1), 4, now), "a week old");
    assert!(!due(&state(24 * 30), &memories(0), 4, now), "no change");
    assert!(due(&state(24), &memories(0)[..5], 4, now), "five removed");
    assert!(due(&state(24), &memories(0), 9, now), "five new relations");

    let edits = |relation_changes| ProfileCurationState {
        relation_changes,
        ..state(24)
    };
    assert!(!due(&edits(4), &memories(0), 4, now));
    assert!(due(&edits(5), &memories(0), 4, now));

    let failed = |hours: i64| ProfileCurationState {
        failed_at: Some(ago(hours)),
        ..ProfileCurationState::default()
    };
    assert!(!due(&failed(0), &memories(3), 4, now));
    assert!(due(&failed(2), &memories(3), 4, now));
    assert!(due(&ProfileCurationState::default(), &memories(0), 4, now));
}

#[tokio::test]
async fn relation_edits_and_failures_are_counted_in_the_store() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let key = crate::account::user::UserKey::for_test("alice");
    let user = User::for_test(store.clone(), "alice");
    user.mark_profile_curated(1, 0, &[], None).await.unwrap();

    for _ in 0..3 {
        store.stale_profile_curation(&key).await.unwrap();
    }

    user.profile_curation_failed(&[], None).await.unwrap();
    // A new handle on the database, as after a restart.
    let user = User::for_test(db.store().await.unwrap(), "alice");
    let state = user.profile_curation_state().await.unwrap();
    assert_eq!(state.relation_changes, 3);
    assert!(state.failed_at.is_some());

    user.mark_profile_curated(1, 0, &[], None).await.unwrap();
    let state = user.profile_curation_state().await.unwrap();
    assert_eq!(state.relation_changes, 0);
    assert!(state.failed_at.is_none());
}
