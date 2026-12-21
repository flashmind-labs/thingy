use super::*;

#[test]
fn memory_length_counts_characters_not_bytes() {
    assert!(check_memory(&"é".repeat(4000)).is_ok());
    assert!(check_memory(&"é".repeat(4001)).is_err());
    assert!(check_memory(" ").is_err());
}

#[tokio::test]
async fn older_memories_get_their_creation_time_and_kind_once() {
    use crate::store::TestDb;
    use chrono::TimeZone;

    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store");
    let user = UserKey::for_test("alice");
    let id = store
        .add_memory(
            &user,
            Fact {
                content: "Alice has a dog named Rex.",
                category: None,
                source: MemorySource::User {},
                valid: None,
                origin: None,
                scope: None,
                at: None,
                kind: None,
                refs: Vec::new(),
            },
        )
        .await
        .unwrap();
    // As stored before `at` and `kind`, made at a known time.
    sqlx::query(
        "DELETE FROM memory_meta WHERE memory_id = $1 AND key IN ('at', 'kind', 'updated')",
    )
    .bind(&id)
    .execute(&store.pool)
    .await
    .unwrap();
    let made = Utc.with_ymd_and_hms(2025, 3, 4, 5, 6, 7).unwrap();
    sqlx::query("UPDATE memories SET created_at = $2 WHERE id = $1")
        .bind(&id)
        .bind(made.timestamp())
        .execute(&store.pool)
        .await
        .unwrap();

    backfill_times(&store.pool).await.unwrap();
    backfill_times(&store.pool).await.unwrap();

    let rows = store.memory_rows(&user).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].at, made);
    assert_eq!(rows[0].kind, MemoryKind::Fact);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memory_meta WHERE memory_id = $1 AND key IN ('at', 'kind')",
    )
    .bind(&id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn memories_with_nul_bytes_are_kept() {
    use crate::store::TestDb;

    let db = TestDb::new().await.expect("test database");
    let store = db.store().await.expect("store");
    let user = UserKey::for_test("alice");
    let fact = |content| Fact {
        content,
        category: None,
        source: MemorySource::User {},
        valid: None,
        origin: Some(Origin {
            reference: "chat\0".to_owned(),
            quote: Some("said\0so".to_owned()),
        }),
        scope: None,
        at: None,
        kind: None,
        refs: Vec::new(),
    };
    let id = store
        .add_memory(&user, fact("Reads\0binary files."))
        .await
        .unwrap();
    store
        .update_memory(&user, &id, fact("Reads\0 binary files often."))
        .await
        .unwrap();

    let rows = store.memory_rows(&user).await.unwrap();
    assert_eq!(rows[0].content, "Reads\u{FFFD} binary files often.");
    let origin = rows[0].origin.as_ref().unwrap();
    assert_eq!(origin.quote.as_deref(), Some("said\u{FFFD}so"));
}
