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
