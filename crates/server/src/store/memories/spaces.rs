//! Which embedding model each user's memories are in, and moving them to another.
//!
//! Every model has its own `MemoryStore` over the one pool; a store reads and
//! writes only its model's vectors (`memory_vectors`), so a search never scores
//! one model's query against another's memories. A user's memories are in the
//! model `memory_spaces.model` names. While `target` is set they move: the
//! mover embeds every memory with the target in batches, then flips `model`
//! in one update, and recall reads the old model until then. A memory written
//! meanwhile gets the old model's vector and is picked up by the move.

use super::{super::Store, USER, history::HISTORY_OF};
use crate::{
    account::user::UserKey,
    memory::memories::{
        embeddings::{Embedders, EmbeddingModel},
        routed_embedding,
    },
    protocol::{EmbeddingModelChoice, EmbeddingMove, EmbeddingSettings},
};
use anyhow::{Context, Result, bail};
use flashmind::memory::MemoryStore;
use sqlx::{PgPool, Row};

/// Longest move error kept, in characters.
const MAX_ERROR_CHARS: usize = 300;

/// One `MemoryStore` per model the server can embed with.
#[derive(Clone)]
pub(crate) struct Spaces {
    pub(crate) embedders: Embedders,
    stores: Vec<MemoryStore>,
}

/// A model and the store of its vectors.
pub(crate) struct Space<'a> {
    pub(crate) model: &'static EmbeddingModel,
    pub(crate) store: &'a MemoryStore,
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
struct SpaceRow {
    model: String,
    target: Option<String>,
    refreshed: Option<String>,
    error: Option<String>,
}

impl Spaces {
    /// A store per model in `embedders`, on `pool`.
    pub(crate) async fn connect(pool: &PgPool, embedders: Embedders) -> Result<Self> {
        let mut stores = Vec::with_capacity(embedders.models.len());

        for embedder in &embedders.models {
            stores.push(
                MemoryStore::connect_postgres(pool.clone(), embedder.provider.clone()).await?,
            );
        }

        Ok(Self { embedders, stores })
    }

    /// The store of model `id`.
    fn space(&self, id: &str) -> Result<Space<'_>> {
        let at = self
            .embedders
            .models
            .iter()
            .position(|e| e.model.id == id)
            .with_context(|| format!("no key in the config embeds with {id}"))?;
        Ok(Space {
            model: self.embedders.models[at].model,
            store: &self.stores[at],
        })
    }

    /// The default model's store, for what reads or writes no vector.
    pub(crate) fn any(&self) -> &MemoryStore {
        self.space(self.embedders.default.id)
            .map(|space| space.store)
            .unwrap_or(&self.stores[0])
    }

    /// The model `picked`, else the server's default.
    fn wanted(&self, picked: Option<&str>) -> &'static EmbeddingModel {
        picked
            .and_then(|id| self.embedders.get(id))
            .map_or(self.embedders.default, |e| e.model)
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

        let model = self.embedders.legacy.id;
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
        let moved = self.space(model)?.store.adopt_legacy_vectors().await?;
        log::info!("memories of {users} users are in {model}: moved {moved} vectors");
        Ok(())
    }
}

impl Store {
    /// Runs `work` with its embedding calls routed and counted for `user`.
    pub(crate) async fn embedding_for<T>(
        &self,
        user: &UserKey,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        routed_embedding::embedding_for(user.as_ref(), self, work).await
    }

    /// The model the user's memories are in now, which recall reads.
    pub(crate) async fn memory_space(&self, user: &UserKey) -> Result<Space<'_>> {
        let row = self.space_row(user).await?;
        self.memories.space(&row.model)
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
    async fn space_row(&self, user: &UserKey) -> Result<SpaceRow> {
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
        let moving = match &row.target {
            Some(target) => Some(self.move_progress(user, &row, target).await?),
            None => None,
        };

        Ok(EmbeddingSettings {
            models: self
                .memories
                .embedders
                .models
                .iter()
                .map(|e| EmbeddingModelChoice {
                    id: e.model.id.to_owned(),
                    label: e.model.label.to_owned(),
                    dimensions: e.model.dimensions,
                    usd_per_million: e.model.usd_per_million,
                })
                .collect(),
            default: self.memories.embedders.default.id.to_owned(),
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
        if let Some(id) = picked
            && self.memories.embedders.get(id).is_none()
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
        if row.target.is_some() && !refreshing {
            self.memories
                .space(&row.model)?
                .store
                .drop_other_vectors(&[(USER, user.as_ref())])
                .await?;
        }

        self.notify_moves();
        Ok(())
    }

    /// The ids of users whose memories are moving, failed moves left out.
    pub(crate) async fn pending_moves(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT user_id FROM memory_spaces WHERE target IS NOT NULL AND error IS NULL",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Embeds up to `batch` of the user's memories for their move, or ends it.
    pub(crate) async fn move_step(&self, user: &UserKey, batch: usize) -> Result<Moved> {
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
            let space = self.memory_space(user).await?;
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
