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
