//! Which embedding model each user's memories are in, and moving them to another.
//!
//! Every model has its own `MemoryStore` over the one pool; a store reads and
//! writes only its model's vectors (`memory_vectors`), so a search never scores
//! one model's query against another's memories. A user's memories are in the
//! model `memory_spaces.model` names. While `target` is set they move: the
//! mover embeds every memory with the target in batches, then flips `model`
//! in one update, and recall reads the old model until then. A memory written
//! meanwhile gets the old model's vector and is picked up by the move.
//!
//! When no embedding provider is configured yet (for example ChatGPT-only mode),
//! `Spaces` keeps a non-embedding base store so Postgres tables exist and
//! metadata/keyword operations continue working until OpenRouter or an OpenAI
//! API key is connected.

use super::{super::Store, USER, history::HISTORY_OF};
use crate::{
    account::user::UserKey,
    memory::memories::{
        embeddings::{Embedder, Embedders, EmbeddingModel},
        routed_embedding,
    },
    protocol::{EmbeddingModelChoice, EmbeddingMove, EmbeddingSettings},
};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use flashmind::memory::{EmbeddingProvider, FlashmemError, MemoryStore};
use sqlx::{PgPool, Row};
use std::sync::{Arc, PoisonError, RwLock};

/// Longest move error kept, in characters.
const MAX_ERROR_CHARS: usize = 300;

/// Placeholder embedder used solely to initialize the Postgres memory schema
/// and perform non-vector reads/deletes when no embedding API key is configured.
struct DisabledEmbedding;

#[async_trait]
impl EmbeddingProvider for DisabledEmbedding {
    async fn embed(&self, _text: &str) -> flashmind::memory::Result<Vec<f32>> {
        Err(FlashmemError::Config(
            "embeddings are not configured on this server".into(),
        ))
    }

    fn dimensions(&self) -> usize {
        1
    }

    fn name(&self) -> &str {
        "disabled"
    }

    fn model(&self) -> &str {
        ""
    }
}

struct SpacesInner {
    embedders: Embedders,
    stores: Vec<MemoryStore>,
}

/// One `MemoryStore` per model the server can embed with, hot-swappable when
/// OpenRouter is connected or disconnected.
#[derive(Clone)]
pub(crate) struct Spaces {
    /// Always available for non-vector operations (`get`, `records`, `delete`, etc.).
    base: MemoryStore,
    inner: Arc<RwLock<SpacesInner>>,
}

/// A model and the store of its vectors.
#[derive(Clone)]
pub(crate) struct Space {
    pub(crate) model: &'static EmbeddingModel,
    pub(crate) store: MemoryStore,
}

/// What one step of a move did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    /// Embedded this many memories; more may be left.
    Some(usize),
    /// Every memory is in the target model now, which recall reads.
    Done,
    /// No move to make: none was asked for, it failed, or it was called off.
    Idle,
}

/// What a user's `memory_spaces` row says.
pub(super) struct SpaceRow {
    model: String,
    target: Option<String>,
    refreshed: Option<String>,
    error: Option<String>,
}

impl Spaces {
    /// A store per model in `embedders`, on `pool`. Works even when `embedders`
    /// is empty (no vector embedding key configured yet).
    pub(crate) async fn connect(pool: &PgPool, embedders: Embedders) -> Result<Self> {
        let base = MemoryStore::connect_postgres(pool.clone(), Arc::new(DisabledEmbedding)).await?;
        let stores = connect_stores(pool, &embedders).await?;
        Ok(Self {
            base,
            inner: Arc::new(RwLock::new(SpacesInner { embedders, stores })),
        })
    }

    /// Replaces the active embedding models live (for example after OpenRouter OAuth).
    pub(crate) async fn replace(&self, pool: &PgPool, embedders: Embedders) -> Result<()> {
        let pool = pool.clone();
        let next_embedders = embedders.clone();
        let handle = tokio::runtime::Handle::current();
        let stores = tokio::task::spawn_blocking(move || {
            handle.block_on(connect_stores(&pool, &next_embedders))
        })
        .await
        .context("connecting embedding stores task failed")??;
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        inner.embedders = embedders;
        inner.stores = stores;
        Ok(())
    }

    pub(crate) fn has_embedders(&self) -> bool {
        !self
            .inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .embedders
            .is_empty()
    }

    pub(crate) fn default_model(&self) -> &'static EmbeddingModel {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .embedders
            .default
    }

    /// The store of model `id`, if an embedder for `id` is active.
    fn try_space(&self, id: &str) -> Option<Space> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let at = inner
            .embedders
            .models
            .iter()
            .position(|e| e.model.id == id)?;
        Some(Space {
            model: inner.embedders.models[at].model,
            store: inner.stores[at].clone(),
        })
    }

    /// What embeds with model `id`, if the server has it.
    fn embedder(&self, id: &str) -> Option<Embedder> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner.embedders.get(id).cloned()
    }

    /// The store of model `id`.
    fn space(&self, id: &str) -> Result<Space> {
        self.try_space(id)
            .with_context(|| format!("no key in the config embeds with {id}"))
    }

    /// A store for operations that read or write no vector.
    pub(crate) fn any(&self) -> MemoryStore {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = inner
            .embedders
            .models
            .iter()
            .position(|e| e.model.id == inner.embedders.default.id)
        {
            return inner.stores[at].clone();
        }
        inner
            .stores
            .first()
            .cloned()
            .unwrap_or_else(|| self.base.clone())
    }

    /// The model `picked`, else the server's default.
    fn wanted(&self, picked: Option<&str>) -> &'static EmbeddingModel {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        picked
            .and_then(|id| inner.embedders.get(id))
            .map_or(inner.embedders.default, |e| e.model)
    }

    fn model_choices(&self) -> (Vec<EmbeddingModelChoice>, String) {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let choices = inner
            .embedders
            .models
            .iter()
            .map(|e| EmbeddingModelChoice {
                id: e.model.id.to_owned(),
                label: e.model.label.to_owned(),
                dimensions: e.model.dimensions,
                usd_per_million: e.model.usd_per_million,
                direct: e.direct,
            })
            .collect();
        (choices, inner.embedders.default.id.to_owned())
    }

    fn has_model(&self, id: &str) -> bool {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .embedders
            .get(id)
            .is_some()
    }

    /// Moves the vectors of a table made before `memory_vectors` into it, as
    /// the legacy model's, giving every user with memories that model.
    pub(crate) async fn adopt_legacy(&self, pool: &PgPool) -> Result<()> {
        let legacy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_attribute
             WHERE attrelid = to_regclass('memories') AND attname = 'embedding' AND NOT attisdropped)",
        )
        .fetch_one(pool)
        .await?;

        if !legacy {
            return Ok(());
        }

        let model = self
            .inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .embedders
            .legacy
            .id;
        let Some(space) = self.try_space(model) else {
            return Ok(());
        };
        let users = sqlx::query(
            "INSERT INTO memory_spaces (user_id, model)
             SELECT DISTINCT value, $1 FROM memory_meta WHERE key = $2
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(model)
        .bind(USER)
        .execute(pool)
        .await?
        .rows_affected();
        let moved = space.store.adopt_legacy_vectors().await?;
        log::info!("memories of {users} users are in {model}: moved {moved} vectors");
        Ok(())
    }
}

async fn connect_stores(pool: &PgPool, embedders: &Embedders) -> Result<Vec<MemoryStore>> {
    let mut stores = Vec::with_capacity(embedders.models.len());

    for embedder in &embedders.models {
        stores.push(MemoryStore::connect_postgres(pool.clone(), embedder.provider.clone()).await?);
    }

    Ok(stores)
}

impl Store {
    /// Hot-swaps the active embedding providers (for example when OpenRouter
    /// OAuth connects or disconnects).
    pub async fn set_embedders(&self, embedders: Embedders) -> Result<()> {
        let enabled = !embedders.is_empty();
        self.memories.replace(&self.pool, embedders).await?;

        if enabled {
            self.memories.adopt_legacy(&self.pool).await?;
            self.notify_moves();
        }

        Ok(())
    }

    /// Whether at least one embedding model is currently active.
    pub fn has_embedders(&self) -> bool {
        self.memories.has_embedders()
    }

    /// The default embedding model metadata (even when no embedder key is active).
    pub(crate) fn default_embedding_model(&self) -> &'static EmbeddingModel {
        self.memories.default_model()
    }

    /// Runs `work` with its embedding calls routed and counted for `user`.
    pub(crate) async fn embedding_for<T>(
        &self,
        user: &UserKey,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        routed_embedding::embedding_for(user.as_ref(), self, work).await
    }

    /// The model the user's memories are in now, which recall reads. Returns
    /// `Ok(None)` when no embedding provider is configured on the server yet.
    pub(crate) async fn memory_space(&self, user: &UserKey) -> Result<Option<Space>> {
        if !self.memories.has_embedders() {
            return Ok(None);
        }

        let row = self.space_row(user).await?;

        match self.memories.try_space(&row.model) {
            Some(space) => Ok(Some(space)),
            None => self.memories.space(&row.model).map(Some),
        }
    }

    /// What `user`'s documents are embedded with: the model their memories are
    /// in now, so one setting decides both. `None` with no embedding provider.
    pub(crate) async fn embedder(&self, user: &UserKey) -> Result<Option<Embedder>> {
        let Some(space) = self.memory_space(user).await? else {
            return Ok(None);
        };
        Ok(self.memories.embedder(space.model.id))
    }

    /// The model `user`'s memories should be in: their pick, else the default.
    async fn wanted_model(&self, user: &UserKey) -> Result<&'static EmbeddingModel> {
        let picked: Option<String> =
            sqlx::query_scalar("SELECT embedding_model FROM users WHERE id = $1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?
                .flatten();
        Ok(self.memories.wanted(picked.as_deref()))
    }

    /// The user's row, made in the model they want when they have none yet.
    pub(super) async fn space_row(&self, user: &UserKey) -> Result<SpaceRow> {
        if let Some(row) = self.read_space_row(user.as_ref()).await? {
            return Ok(row);
        }

        let wanted = self.wanted_model(user).await?;
        sqlx::query(
            "INSERT INTO memory_spaces (user_id, model) VALUES ($1, $2)
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(user.as_ref())
        .bind(wanted.id)
        .execute(&self.pool)
        .await?;
        self.read_space_row(user.as_ref())
            .await?
            .context("the memory space was just made")
    }

    async fn read_space_row(&self, user: &str) -> Result<Option<SpaceRow>> {
        let row = sqlx::query(
            "SELECT model, target, refreshed, error FROM memory_spaces WHERE user_id = $1",
        )
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| {
            Ok(SpaceRow {
                model: row.try_get(0)?,
                target: row.try_get(1)?,
                refreshed: row.try_get(2)?,
                error: row.try_get(3)?,
            })
        })
        .transpose()
    }

    /// The models the user can pick, their pick and how a move is going.
    pub(crate) async fn embedding_settings(&self, user: &UserKey) -> Result<EmbeddingSettings> {
        let row = self.space_row(user).await?;
        let picked: Option<String> =
            sqlx::query_scalar("SELECT embedding_model FROM users WHERE id = $1")
                .bind(user.as_ref())
                .fetch_optional(&self.pool)
                .await?
                .flatten();
        let (models, default) = self.memories.model_choices();
        let moving = if self.memories.has_embedders() {
            match &row.target {
                Some(target) => Some(self.move_progress(user, &row, target).await?),
                None => None,
            }
        } else {
            None
        };

        Ok(EmbeddingSettings {
            models,
            default,
            picked,
            current: row.model,
            moving,
        })
    }

    async fn move_progress(
        &self,
        user: &UserKey,
        row: &SpaceRow,
        target: &str,
    ) -> Result<EmbeddingMove> {
        let total: i64 =
            sqlx::query_scalar("SELECT count(*) FROM memory_meta WHERE key = $1 AND value = $2")
                .bind(USER)
                .bind(user.as_ref())
                .fetch_one(&self.pool)
                .await?;
        let total = u32::try_from(total)?;
        let done = if *target == row.model {
            let done: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM memory_meta WHERE key = $1 AND value = $2 AND memory_id <= $3",
            )
            .bind(USER)
            .bind(user.as_ref())
            .bind(row.refreshed.as_deref().unwrap_or_default())
            .fetch_one(&self.pool)
            .await?;
            u32::try_from(done)?
        } else {
            let missing = self
                .memories
                .space(target)?
                .store
                .count_missing_vectors(&[(USER, user.as_ref())])
                .await?;
            total.saturating_sub(u32::try_from(missing)?)
        };

        Ok(EmbeddingMove {
            to: target.to_owned(),
            done,
            total,
            error: row.error.clone(),
        })
    }

    /// Saves the user's pick, `None` for the server's default, and starts
    /// moving their memories to it. Refused while a move runs.
    pub(crate) async fn set_embedding_model(
        &self,
        user: &UserKey,
        picked: Option<&str>,
    ) -> Result<()> {
        if !self.memories.has_embedders() {
            bail!("connect OpenRouter or configure an OpenAI API key to enable embeddings");
        }

        if let Some(id) = picked
            && !self.memories.has_model(id)
        {
            bail!("{id} is not a model this server embeds with");
        }

        let row = self.space_row(user).await?;

        if row.target.is_some() && row.error.is_none() {
            bail!("memories are still moving to another model");
        }

        sqlx::query("UPDATE users SET embedding_model = $2 WHERE id = $1")
            .bind(user.as_ref())
            .bind(picked)
            .execute(&self.pool)
            .await?;
        self.reconcile_space(user).await
    }

    /// Restarts a move that failed.
    pub(crate) async fn retry_embedding_move(&self, user: &UserKey) -> Result<()> {
        sqlx::query(
            "UPDATE memory_spaces SET error = NULL, updated_at = now()
             WHERE user_id = $1 AND target IS NOT NULL",
        )
        .bind(user.as_ref())
        .execute(&self.pool)
        .await?;
        self.notify_moves();
        Ok(())
    }

    /// Re-embeds the user's memories: moves them to the model they want, or
    /// when they are in it already, embeds them again in place.
    pub(crate) async fn reembed_memories(&self, user: &UserKey) -> Result<()> {
        if !self.memories.has_embedders() {
            bail!("connect OpenRouter or configure an OpenAI API key to enable embeddings");
        }

        self.reconcile_space(user).await?;
        sqlx::query(
            "UPDATE memory_spaces
             SET target = COALESCE(target, model),
                 refreshed = CASE WHEN target IS NULL THEN '' ELSE refreshed END,
                 error = NULL, updated_at = now()
             WHERE user_id = $1",
        )
        .bind(user.as_ref())
        .execute(&self.pool)
        .await?;
        self.notify_moves();
        Ok(())
    }

    /// Starts, redirects or calls off the user's move so they end up in the model they want.
    pub(crate) async fn reconcile_space(&self, user: &UserKey) -> Result<()> {
        if !self.memories.has_embedders() {
            return Ok(());
        }

        let wanted = self.wanted_model(user).await?;
        let row = self.space_row(user).await?;
        let refreshing = row.target.as_deref() == Some(row.model.as_str());
        let target = if wanted.id == row.model {
            row.target.clone().filter(|_| refreshing)
        } else {
            Some(wanted.id.to_owned())
        };

        if target == row.target {
            return Ok(());
        }

        sqlx::query(
            "UPDATE memory_spaces SET target = $2, refreshed = NULL, error = NULL, updated_at = now()
             WHERE user_id = $1",
        )
        .bind(user.as_ref())
        .bind(&target)
        .execute(&self.pool)
        .await?;

        // What a called off move embedded is of no use now.
        if row.target.is_some()
            && !refreshing
            && let Some(space) = self.memories.try_space(&row.model)
        {
            space
                .store
                .drop_other_vectors(&[(USER, user.as_ref())])
                .await?;
        }

        self.notify_moves();
        Ok(())
    }

    /// The ids of users whose memories are moving, failed moves left out.
    pub(crate) async fn pending_moves(&self) -> Result<Vec<String>> {
        if !self.memories.has_embedders() {
            return Ok(Vec::new());
        }

        Ok(sqlx::query_scalar(
            "SELECT user_id FROM memory_spaces WHERE target IS NOT NULL AND error IS NULL",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Embeds up to `batch` of the user's memories for their move, or ends it.
    pub(crate) async fn move_step(&self, user: &UserKey, batch: usize) -> Result<Moved> {
        if !self.memories.has_embedders() {
            return Ok(Moved::Idle);
        }

        self.embedding_for(user, async {
            let Some(row) = self.read_space_row(user.as_ref()).await? else {
                return Ok(Moved::Idle);
            };
            let Some(target) = row.target.clone().filter(|_| row.error.is_none()) else {
                return Ok(Moved::Idle);
            };

            if target == row.model {
                return self.refresh_step(user, &row, batch).await;
            }

            let space = self.memories.space(&target)?;

            // Memories first, then their earlier versions.
            for key in [USER, HISTORY_OF] {
                let embedded = space
                    .store
                    .embed_missing(&[(key, user.as_ref())], batch)
                    .await?;

                if embedded > 0 {
                    return Ok(Moved::Some(embedded));
                }
            }

            let flipped = sqlx::query(
                "UPDATE memory_spaces SET model = target, target = NULL, refreshed = NULL, updated_at = now()
                 WHERE user_id = $1 AND target = $2 AND error IS NULL",
            )
            .bind(user.as_ref())
            .bind(&target)
            .execute(&self.pool)
            .await?
            .rows_affected();

            if flipped == 0 {
                return Ok(Moved::Idle);
            }

            // A memory written between the last batch and the flip has only the
            // old model's vector, which goes next.
            for key in [USER, HISTORY_OF] {
                while space
                    .store
                    .embed_missing(&[(key, user.as_ref())], batch)
                    .await?
                    > 0
                {}

                space
                    .store
                    .drop_other_vectors(&[(key, user.as_ref())])
                    .await?;
            }

            Ok(Moved::Done)
        })
        .await
    }

    /// Embeds the next `batch` memories again in the model they are in.
    async fn refresh_step(&self, user: &UserKey, row: &SpaceRow, batch: usize) -> Result<Moved> {
        let after = row.refreshed.clone().unwrap_or_default();
        let next: Vec<(String, String)> = sqlx::query_as(
            "SELECT m.id, m.content FROM memories m
             JOIN memory_meta u ON u.memory_id = m.id AND u.key = $1 AND u.value = $2
             WHERE m.id > $3 ORDER BY m.id LIMIT $4",
        )
        .bind(USER)
        .bind(user.as_ref())
        .bind(&after)
        .bind(i64::try_from(batch)?)
        .fetch_all(&self.pool)
        .await?;

        let Some((last, _)) = next.last() else {
            sqlx::query(
                "UPDATE memory_spaces SET target = NULL, refreshed = NULL, updated_at = now()
                 WHERE user_id = $1 AND target = model",
            )
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
            return Ok(Moved::Done);
        };

        let space = self.memories.space(&row.model)?;
        let texts: Vec<&str> = next.iter().map(|(_, text)| text.as_str()).collect();
        let vectors = space.store.embedder().embed_batch(&texts).await?;

        for ((id, _), vector) in next.iter().zip(vectors) {
            space.store.reindex(id, vector).await?;
        }

        sqlx::query(
            "UPDATE memory_spaces SET refreshed = $3, updated_at = now()
             WHERE user_id = $1 AND target = $2",
        )
        .bind(user.as_ref())
        .bind(&row.model)
        .bind(last)
        .execute(&self.pool)
        .await?;
        Ok(Moved::Some(next.len()))
    }

    /// Stops the user's move until they retry, keeping why.
    pub(crate) async fn fail_move(&self, user: &UserKey, error: &str) -> Result<()> {
        let error: String = error.chars().take(MAX_ERROR_CHARS).collect();
        sqlx::query(
            "UPDATE memory_spaces SET error = $2, updated_at = now()
             WHERE user_id = $1 AND target IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Embeds up to `batch` of the user's memories that have no vector in
    /// the model they are in, such as ones written while their move ended.
    pub(crate) async fn heal_vectors(&self, user: &UserKey, batch: usize) -> Result<usize> {
        self.embedding_for(user, async {
            let Some(space) = self.memory_space(user).await? else {
                return Ok(0);
            };
            Ok(space
                .store
                .embed_missing(&[(USER, user.as_ref())], batch)
                .await?)
        })
        .await
    }

    /// Wakes the mover after a move starts or changes.
    fn notify_moves(&self) {
        self.moves_changed.notify_one();
    }
}

#[cfg(test)]
#[path = "../../tests/store_memories_spaces.rs"]
mod tests;
