use super::*;
use crate::{
    memory::memories::embeddings::{Cut, Embedder},
    protocol::MemorySource,
    store::{Fact, Scope, Scored, TestDb, WORDS, WORDS_32, WordEmbedder},
};
use async_trait::async_trait;
use flashmind::memory::EmbeddingProvider;
use std::sync::Arc;

const FACTS: [&str; 5] = [
    "Alice has a dog named Rex.",
    "Lives at 4 Elm Street, Oslo.",
    "Speaks Spanish, English, Dutch and Catalan.",
    "Has a mortgage with Santander.",
    "The user prefers tea over coffee.",
];

fn fact(content: &str) -> Fact<'_> {
    Fact {
        content,
        category: None,
        source: MemorySource::User {},
        valid: None,
        origin: None,
        scope: None,
        at: None,
        kind: None,
        refs: Vec::new(),
    }
}

async fn store_with_facts(db: &TestDb, user: &UserKey) -> Store {
    let store = db.store().await.expect("store");

    for content in FACTS {
        store.add_memory(user, fact(content)).await.unwrap();
    }

    store
}

async fn vectors_of(store: &Store, model: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM memory_vectors WHERE model = $1")
        .bind(model)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

/// The ids and models `similar_memories` finds for "dog Rex", at the duplicate cut and none.
async fn recall(store: &Store, user: &UserKey) -> Vec<(String, &'static str)> {
    store
        .similar_memories(user, "Alice has a dog named Rex", Cut::Duplicate, 10)
        .await
        .unwrap()
        .into_iter()
        .map(|found| (found.row.content, found.model.id))
        .collect()
}

#[tokio::test]
async fn memories_are_marked_with_their_model_and_a_new_pick_starts_a_move() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    let store = store_with_facts(&db, &user).await;

    let settings = store.embedding_settings(&user).await.unwrap();
    assert_eq!(settings.current, WORDS.id);
    assert_eq!(settings.default, WORDS.id);
    assert_eq!(settings.picked, None);
    assert!(settings.moving.is_none());
    assert_eq!(vectors_of(&store, WORDS.id).await, 5);

    store
        .set_embedding_model(&user, Some(WORDS_32.id))
        .await
        .unwrap();
    let settings = store.embedding_settings(&user).await.unwrap();
    let moving = settings.moving.expect("a move starts");
    assert_eq!(settings.picked.as_deref(), Some(WORDS_32.id));
    assert_eq!(settings.current, WORDS.id);
    assert_eq!(
        (moving.to.as_str(), moving.done, moving.total),
        (WORDS_32.id, 0, 5)
    );
    assert!(moving.error.is_none());

    // Switching is refused until the move ends, and so is a model the server lacks.
    assert!(store.set_embedding_model(&user, None).await.is_err());
    assert_eq!(store.move_step(&user, 100).await.unwrap(), Moved::Some(5));
    assert_eq!(store.move_step(&user, 100).await.unwrap(), Moved::Done);
    assert!(
        store
            .set_embedding_model(&user, Some("vendor/unknown"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_changed_default_moves_users_who_picked_none() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    store_with_facts(&db, &user).await;

    let store = db
        .store_with(WordEmbedder::embedders(&WORDS_32, &[&WORDS, &WORDS_32]))
        .await
        .unwrap();
    store.reconcile_space(&user).await.unwrap();

    let settings = store.embedding_settings(&user).await.unwrap();
    assert_eq!(settings.current, WORDS.id);
    assert_eq!(
        settings.moving.map(|moving| moving.to),
        Some(WORDS_32.id.to_owned())
    );
    assert_eq!(
        store.pending_moves().await.unwrap(),
        vec!["alice".to_owned()]
    );
}

#[tokio::test]
async fn a_move_resumes_after_a_restart_and_flips_at_the_end() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    let store = store_with_facts(&db, &user).await;
    store
        .set_embedding_model(&user, Some(WORDS_32.id))
        .await
        .unwrap();
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Some(2));
    drop(store);

    // A restart: a new store on the same database picks the move up.
    let store = db.store().await.unwrap();
    assert_eq!(
        store.pending_moves().await.unwrap(),
        vec!["alice".to_owned()]
    );
    let moving = store
        .embedding_settings(&user)
        .await
        .unwrap()
        .moving
        .unwrap();
    assert_eq!((moving.done, moving.total), (2, 5));
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Some(2));
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Some(1));
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Done);
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Idle);

    let settings = store.embedding_settings(&user).await.unwrap();
    assert_eq!(settings.current, WORDS_32.id);
    assert!(settings.moving.is_none());
    assert_eq!(vectors_of(&store, WORDS_32.id).await, 5);
    assert_eq!(vectors_of(&store, WORDS.id).await, 0);
    assert!(store.pending_moves().await.unwrap().is_empty());
}

#[tokio::test]
async fn recall_during_a_move_reads_the_old_model_only() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    let store = store_with_facts(&db, &user).await;
    let before = recall(&store, &user).await;
    assert_eq!(
        before,
        vec![("Alice has a dog named Rex.".to_owned(), WORDS.id)]
    );

    store
        .set_embedding_model(&user, Some(WORDS_32.id))
        .await
        .unwrap();
    store.move_step(&user, 3).await.unwrap();
    // Written mid-move: it gets the old model's vector, and the move embeds it too.
    store
        .add_memory(&user, fact("Alice walks her dog Rex daily."))
        .await
        .unwrap();

    let rex = |found: &[Scored]| {
        found
            .iter()
            .filter(|found| found.row.content.contains("Rex"))
            .count()
    };
    let during = store
        .similar_memories(&user, "dog Rex", Cut::Recallable, 10)
        .await
        .unwrap();
    assert_eq!(rex(&during), 2);
    assert!(during.iter().all(|found| found.model.id == WORDS.id));
    let searched = store
        .search_memories(&user, "dog Rex", None, Some(&Scope::User), 10)
        .await
        .unwrap();
    assert!(searched.iter().all(|found| found.model.id == WORDS.id));

    while store.move_step(&user, 3).await.unwrap() != Moved::Done {}

    let after = store
        .similar_memories(&user, "dog Rex", Cut::Recallable, 10)
        .await
        .unwrap();
    assert_eq!(rex(&after), 2);
    assert!(after.iter().all(|found| found.model.id == WORDS_32.id));
}

#[tokio::test]
async fn an_edit_mid_move_is_embedded_again_before_the_flip() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    let store = store_with_facts(&db, &user).await;
    store
        .set_embedding_model(&user, Some(WORDS_32.id))
        .await
        .unwrap();
    store.move_step(&user, 100).await.unwrap();
    let id = store.memory_rows(&user).await.unwrap()[0].id.clone();

    store
        .update_memory(&user, &id, fact("Owns a cat called Miso."))
        .await
        .unwrap();

    let moving = store
        .embedding_settings(&user)
        .await
        .unwrap()
        .moving
        .unwrap();
    assert_eq!((moving.done, moving.total), (4, 5));
    assert_eq!(store.move_step(&user, 100).await.unwrap(), Moved::Some(1));
    assert_eq!(store.move_step(&user, 100).await.unwrap(), Moved::Done);
    let found = store
        .similar_memories(&user, "cat Miso", Cut::Recall, 10)
        .await
        .unwrap();
    assert_eq!(found[0].row.id, id);
}

/// Embeds nothing, as a provider that refuses the model would.
struct Refusing;

#[async_trait]
impl EmbeddingProvider for Refusing {
    async fn embed(&self, _text: &str) -> flashmind::memory::Result<Vec<f32>> {
        Err(flashmind::memory::FlashmemError::Memory(
            "404: no endpoint for this model".into(),
        ))
    }

    fn dimensions(&self) -> usize {
        WORDS_32.dimensions as usize
    }

    fn name(&self) -> &str {
        "refusing"
    }

    fn model(&self) -> &str {
        WORDS_32.id
    }
}

#[tokio::test]
async fn a_failed_move_waits_for_a_retry_or_a_switch_back() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    store_with_facts(&db, &user).await;
    let mut embedders = WordEmbedder::embedders(&WORDS, &[&WORDS]);
    embedders.models.push(Embedder {
        model: &WORDS_32,
        provider: Arc::new(Refusing),
        direct: false,
        pages: None,
    });
    let store = db.store_with(embedders).await.unwrap();
    store
        .set_embedding_model(&user, Some(WORDS_32.id))
        .await
        .unwrap();

    let error = store.move_step(&user, 2).await.unwrap_err();
    store.fail_move(&user, &format!("{error:#}")).await.unwrap();
    let moving = store
        .embedding_settings(&user)
        .await
        .unwrap()
        .moving
        .unwrap();
    assert!(moving.error.as_deref().unwrap().contains("no endpoint"));
    assert!(store.pending_moves().await.unwrap().is_empty());
    assert_eq!(store.move_step(&user, 2).await.unwrap(), Moved::Idle);

    store.retry_embedding_move(&user).await.unwrap();
    assert_eq!(
        store.pending_moves().await.unwrap(),
        vec!["alice".to_owned()]
    );
    store.fail_move(&user, "again").await.unwrap();

    // Switching back calls the move off; recall never left the old model.
    store
        .set_embedding_model(&user, Some(WORDS.id))
        .await
        .unwrap();
    let settings = store.embedding_settings(&user).await.unwrap();
    assert_eq!(settings.current, WORDS.id);
    assert!(settings.moving.is_none());
    assert_eq!(
        recall(&store, &user).await,
        vec![("Alice has a dog named Rex.".to_owned(), WORDS.id)]
    );
}

#[tokio::test]
async fn reembedding_in_the_same_model_goes_through_every_memory_once() {
    let db = TestDb::new().await.expect("test database");
    let user = UserKey::for_test("alice");
    let store = store_with_facts(&db, &user).await;
    // Vectors gone stale: every memory carries the mortgage's.
    sqlx::query(
        "UPDATE memory_vectors SET embedding = (
             SELECT v.embedding FROM memory_vectors v JOIN memories m ON m.id = v.memory_id
             WHERE m.content LIKE 'Has a mortgage%')",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    assert!(recall(&store, &user).await.is_empty());

    store.reembed_memories(&user).await.unwrap();
    let moving = store
        .embedding_settings(&user)
        .await
        .unwrap()
        .moving
        .unwrap();
    assert_eq!(
        (moving.to.as_str(), moving.done, moving.total),
        (WORDS.id, 0, 5)
    );
    assert_eq!(store.move_step(&user, 3).await.unwrap(), Moved::Some(3));
    let moving = store
        .embedding_settings(&user)
        .await
        .unwrap()
        .moving
        .unwrap();
    assert_eq!(moving.done, 3);
    assert_eq!(store.move_step(&user, 3).await.unwrap(), Moved::Some(2));
    assert_eq!(store.move_step(&user, 3).await.unwrap(), Moved::Done);

    assert!(
        store
            .embedding_settings(&user)
            .await
            .unwrap()
            .moving
            .is_none()
    );
    assert_eq!(recall(&store, &user).await.len(), 1);
}

#[tokio::test]
async fn vectors_from_before_the_setting_are_adopted_as_the_legacy_model() {
    let db = TestDb::new().await.expect("test database");
    let pool = db.raw_pool().await.unwrap();
    // The memory tables as a server before the setting left them.
    sqlx::raw_sql(
        "CREATE EXTENSION IF NOT EXISTS vector;
         CREATE TABLE memories (
             id TEXT PRIMARY KEY, content TEXT NOT NULL, created_at BIGINT NOT NULL,
             expires_at BIGINT, embedding vector(64) NOT NULL,
             fts tsvector GENERATED ALWAYS AS (to_tsvector('simple', content)) STORED
         );
         CREATE TABLE memory_meta (
             memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
             key TEXT NOT NULL, value TEXT NOT NULL
         );",
    )
    .execute(&pool)
    .await
    .unwrap();
    let vector = WordEmbedder { model: &WORDS }
        .embed("Alice has a dog named Rex.")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO memories (id, content, created_at, embedding)
         VALUES ('0123456789abcdef', 'Alice has a dog named Rex.', 1, $1::vector)",
    )
    .bind(format!("{vector:?}"))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO memory_meta (memory_id, key, value)
         VALUES ('0123456789abcdef', 'user', 'alice')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // The legacy model is not the default: the user moves on from it.
    let mut embedders = WordEmbedder::embedders(&WORDS_32, &[&WORDS, &WORDS_32]);
    embedders.legacy = &WORDS;
    let store = db.store_with(embedders).await.unwrap();
    let user = UserKey::for_test("alice");
    let settings = store.embedding_settings(&user).await.unwrap();
    assert_eq!(settings.current, WORDS.id);
    assert_eq!(vectors_of(&store, WORDS.id).await, 1);
    assert_eq!(recall(&store, &user).await.len(), 1);
}
