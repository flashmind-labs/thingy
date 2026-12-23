use super::*;
use crate::{
    protocol::MessageBody,
    store::{TestDb, TurnsToDelete, test_chat, test_turn},
};
use std::collections::HashSet;

/// A page as short labels, oldest first.
fn labels(page: &UpdatePage) -> Vec<String> {
    page.updates
        .iter()
        .map(|update| match update {
            Update::Message { message, .. } => match &message.body {
                MessageBody::User { content, .. } => format!("user:{content}"),
                MessageBody::Assistant { content } => format!("thingy:{content}"),
                MessageBody::Member { content, .. } => format!("member:{content}"),
                MessageBody::Thingy { content } => format!("thingy:{content}"),
                other => format!("{other:?}"),
            },
            Update::Deleted { .. } => "deleted".to_owned(),
            Update::Chat { .. } => "chat".to_owned(),
            Update::ChatDeleted { .. } => "chat_deleted".to_owned(),
        })
        .collect()
}

#[tokio::test]
async fn a_client_gets_what_it_lacks_and_hears_of_deletes() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let (alice, bob) = (UserKey::for_test("alice"), UserKey::for_test("bob"));
    let s1 = test_chat("s1");
    test_turn(&store, &alice, s1, "one", 1000).await.unwrap();
    test_turn(&store, &alice, s1, "two", 2000).await.unwrap();

    let all = store.updates_page(&alice, 0).await.unwrap();
    assert_eq!(
        labels(&all),
        [
            "chat",
            "user:one",
            "thingy:re: one",
            "user:two",
            "thingy:re: two"
        ]
    );
    assert!(!all.more && !all.reset);
    let ids: Vec<i64> = all
        .updates
        .iter()
        .map(|update| match update {
            Update::Message { update_id, .. }
            | Update::Deleted { update_id, .. }
            | Update::Chat { update_id, .. }
            | Update::ChatDeleted { update_id, .. } => *update_id,
        })
        .collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(all.last, *ids.last().unwrap());

    let none = store.updates_page(&alice, all.last).await.unwrap();
    assert!(none.updates.is_empty());
    assert_eq!(none.last, all.last);
    assert!(
        store
            .updates_page(&bob, 0)
            .await
            .unwrap()
            .updates
            .is_empty()
    );

    store
        .delete_turn(&alice, s1, 1000, TurnsToDelete::One)
        .await
        .unwrap();
    let since = store.updates_page(&alice, all.last).await.unwrap();
    assert_eq!(labels(&since), ["deleted", "deleted"]);
    // A client starting now never sees the deleted messages.
    let fresh = store.updates_page(&alice, 0).await.unwrap();
    assert_eq!(
        labels(&fresh),
        ["chat", "user:two", "thingy:re: two", "deleted", "deleted"]
    );
}

#[tokio::test]
async fn a_client_behind_dropped_tombstones_starts_over() {
    let db = TestDb::new().await.unwrap();
    let store = db.store().await.unwrap();
    let alice = UserKey::for_test("alice");
    let s1 = test_chat("s1");
    test_turn(&store, &alice, s1, "one", 1000).await.unwrap();
    test_turn(&store, &alice, s1, "two", 2000).await.unwrap();
    store
        .delete_turn(&alice, s1, 1000, TurnsToDelete::One)
        .await
        .unwrap();
    let last = store.last_update(alice.as_ref()).await.unwrap();
    assert_eq!(store.prune_updates().await.unwrap(), 0);

    sqlx::query("UPDATE updates SET updated_at = now() - interval '40 days' WHERE op = 'deleted'")
        .execute(store.pool())
        .await
        .unwrap();
    assert_eq!(store.prune_updates().await.unwrap(), 1);
    let behind = store.updates_page(&alice, 1).await.unwrap();
    assert!(behind.reset);
    assert_eq!(labels(&behind), ["chat", "user:two", "thingy:re: two"]);
    let current = store.updates_page(&alice, last).await.unwrap();
    assert!(!current.reset && current.updates.is_empty());
    // A copy from another database is ahead of this log.
    let ahead = store.updates_page(&alice, last + 1).await.unwrap();
    assert!(ahead.reset);
    assert_eq!(labels(&ahead), labels(&behind));
    assert!(!store.updates_page(&alice, 0).await.unwrap().reset);
}

#[tokio::test]
async fn a_rebuild_continues_across_pages_below_the_reset_threshold() {
    for (count, bytes) in [(PAGE_UPDATES + 1, 1), (5, PAGE_BYTES / 2)] {
        let db = TestDb::new().await.unwrap();
        let store = db.store().await.unwrap();
        let alice = UserKey::for_test("alice");
        let chat = test_chat("paged");
        test_turn(&store, &alice, chat, "hi", 1000).await.unwrap();
        let before = store.last_update(alice.as_ref()).await.unwrap();
        sqlx::query(
            "WITH added AS (
                     INSERT INTO messages (chat_id, role, content)
                     SELECT $1, 'beep', repeat('x', $2) FROM generate_series(1, $3::bigint)
                     RETURNING id
                 ), logged AS (
                     INSERT INTO updates (user_id, update_id, chat_id, message_id, op)
                     SELECT $4, $5 + row_number() OVER (ORDER BY id), $1, id, 'message'
                     FROM added RETURNING update_id
                 )
                 UPDATE sync_counters SET last = (SELECT max(update_id) FROM logged),
                     pruned_below = (SELECT max(update_id) + 1 FROM logged)
                 WHERE user_id = $4",
        )
        .bind(chat)
        .bind(bytes as i32)
        .bind(count)
        .bind(alice.as_ref())
        .bind(before)
        .execute(store.pool())
        .await
        .unwrap();
        let newest = store.last_update(alice.as_ref()).await.unwrap();

        // A chat logged again keeps one row, so ids have gaps.
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM updates WHERE user_id = $1")
            .bind(alice.as_ref())
            .fetch_one(store.pool())
            .await
            .unwrap();

        // Both a new device and a stale cache must finish the rebuild.
        for start in [0, before] {
            let mut cursor = start;
            let mut seen = HashSet::new();
            let mut finished = false;

            for page_number in 0..count + 2 {
                let page = store.updates_page(&alice, cursor).await.unwrap();
                assert_eq!(page.reset, start > 0 && page_number == 0);
                assert!(page.last.abs() > cursor.abs() || page_number == 0);

                for update in &page.updates {
                    let id = match update {
                        Update::Chat { update_id, .. } | Update::Message { update_id, .. } => {
                            *update_id
                        }
                        other => panic!("unexpected update: {other:?}"),
                    };
                    assert!(seen.insert(id), "a page repeated an update");
                }
                cursor = page.last;

                if !page.more {
                    finished = true;
                    break;
                }

                assert!(cursor < 0, "rebuild cursor must bypass the reset threshold");
            }

            assert!(finished, "the rebuild must finish");
            assert_eq!(seen.len() as i64, kept);
            assert_eq!(cursor, newest);
            let tail = store.updates_page(&alice, cursor).await.unwrap();
            assert!(!tail.reset && !tail.more && tail.updates.is_empty());
        }
    }
}
