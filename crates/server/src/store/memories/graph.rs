//! A derived index over live memories. Ownership, dates and provenance stay on the fact.
use super::{MemoryRow, Scored, Store};
use crate::{
    account::user::UserKey,
    memory::memories::{embeddings::EmbeddingModel, graph::Observation},
    protocol::{MemoryAudit, ReviewMemory},
};
use anyhow::{Result, ensure};
use pgvector::Vector;
use sqlx::{PgPool, types::Json};
use std::collections::HashMap;
use uuid::Uuid;

/// Flashmind creates memories and installs pgvector after the application migrations.
pub(in crate::store) async fn init_graph(pool: &PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('memory_observations_schema'))")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS memory_observations (
            memory_id text PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
            scope text NOT NULL,
            entities uuid[] NOT NULL,
            observation jsonb,
            model text NOT NULL,
            embedding vector
         );
         ALTER TABLE memory_observations ADD COLUMN IF NOT EXISTS reviewed boolean NOT NULL DEFAULT false;
         CREATE INDEX IF NOT EXISTS memory_entities ON memory_observations USING gin(entities);
         CREATE OR REPLACE FUNCTION invalidate_observation() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
            DELETE FROM memory_observations WHERE memory_id = NEW.id;
            RETURN NEW;
         END $$;
         CREATE OR REPLACE TRIGGER invalidate_observation AFTER UPDATE OF content ON memories
         FOR EACH ROW EXECUTE FUNCTION invalidate_observation();",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Which facts to read for indexing.
#[derive(Clone, Copy)]
enum Pending<'a> {
    /// The newest without a vector of the current model.
    Newest,
    /// Those of these ids that have no annotation.
    Written(&'a [String]),
    /// Annotated ones whose vector is of another model.
    Stale,
}

pub(crate) enum ObservationWrite<'a> {
    Index,
    Replace,
    Review(&'a ReviewMemory),
}

/// Entities shared across more than this many memories in one scope are broad
/// hubs (such as the user or assistant themselves) rather than specific links.
const MAX_RELATED_ENTITY_DEGREE: i64 = 25;

pub(crate) enum Candidates<'a> {
    Direct {
        floor: f32,
    },
    Related {
        floor: f32,
        seeds: &'a [String],
        seen: &'a [String],
    },
}

pub(crate) struct RecallVector {
    model: &'static EmbeddingModel,
    embedding: Vector,
}

impl Store {
    /// One scope per call, so the model never resolves names across scopes.
    pub(crate) async fn observation_batch(
        &self,
        user: &UserKey,
    ) -> Result<(usize, Vec<MemoryRow>)> {
        self.observations_due(user, Pending::Newest).await
    }

    /// The facts among `ids` that nothing annotated yet, of any scope.
    pub(crate) async fn unindexed(&self, user: &UserKey, ids: &[String]) -> Result<Vec<MemoryRow>> {
        let Some(space) = self.memory_space(user).await? else {
            return Ok(Vec::new());
        };
        self.pending_observations(user, space.model, Pending::Written(ids))
            .await
    }

    /// Rebuilds one batch of vectors left in another model; returns how many.
    pub(crate) async fn refresh_observations(&self, user: &UserKey) -> Result<usize> {
        Ok(self.observations_due(user, Pending::Stale).await?.0)
    }

    async fn observations_due(
        &self,
        user: &UserKey,
        which: Pending<'_>,
    ) -> Result<(usize, Vec<MemoryRow>)> {
        let Some(space) = self.memory_space(user).await? else {
            return Ok((0, Vec::new()));
        };
        let mut rows = self.pending_observations(user, space.model, which).await?;
        // One scope per call.
        if let Some(scope) = rows.first().map(|row| row.scope.clone()) {
            rows.retain(|row| row.scope == scope);
        }
        let Some(first) = rows.first() else {
            return Ok((0, Vec::new()));
        };
        let scope = first.scope.stored().unwrap_or_default();
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();

        // On a model change reuse the extraction, rebuilding just the vector.
        let previous: Vec<(String, Json<Observation>)> = sqlx::query_as(
            "SELECT o.memory_id, o.observation FROM memory_observations o
             JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
             WHERE o.memory_id=ANY($2) AND o.scope=$3 AND o.observation IS NOT NULL",
        )
        .bind(user.as_ref())
        .bind(&ids)
        .bind(&scope)
        .fetch_all(&self.pool)
        .await?;
        let mut previous: HashMap<_, _> = previous.into_iter().collect();
        let (refresh, new): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|r| previous.contains_key(&r.id));
        let mut indexed = Vec::new();

        for row in refresh {
            let item = previous.remove(&row.id).map(|Json(o)| o);
            indexed.push((row, item));
        }

        let refreshed = self
            .save_observations(user, indexed, ObservationWrite::Index)
            .await?
            .len();
        Ok((refreshed, new))
    }

    async fn pending_observations(
        &self,
        user: &UserKey,
        model: &EmbeddingModel,
        which: Pending<'_>,
    ) -> Result<Vec<MemoryRow>> {
        let (only, stale) = match which {
            Pending::Newest => (None, false),
            Pending::Written(ids) => (Some(ids), false),
            Pending::Stale => (None, true),
        };
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT m.id FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             JOIN memory_meta k ON k.memory_id=m.id AND k.key='kind'
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE k.value NOT IN ('action','event')
               AND (o.memory_id IS NULL OR (o.model <> $2 AND o.embedding IS NOT NULL))
               AND ($3::text[] IS NULL OR (m.id = ANY($3) AND o.memory_id IS NULL))
               AND (NOT $4 OR o.memory_id IS NOT NULL)
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
             ORDER BY m.created_at DESC, m.id LIMIT 16",
        )
        .bind(user.as_ref())
        .bind(model.id)
        .bind(only)
        .bind(stale)
        .fetch_all(&self.pool)
        .await?;
        let mut rows = self.memories_by_ids(user, &ids).await?;
        rows.sort_by_key(|row| ids.iter().position(|id| id == &row.id));
        rows.retain(|row| !row.kind.is_episode());
        Ok(rows)
    }

    pub(crate) async fn known_observations(
        &self,
        user: &UserKey,
        rows: &[MemoryRow],
    ) -> Result<Vec<Observation>> {
        let Some(first) = rows.first() else {
            return Ok(Vec::new());
        };
        let scope = first.scope.stored().unwrap_or_default();
        let text = rows
            .iter()
            .map(|r| r.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let known: Vec<Json<Observation>> = sqlx::query_scalar(
            "SELECT o.observation FROM memory_observations o
                 JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
                 JOIN memories m ON m.id=o.memory_id
                 WHERE o.scope=$2 AND cardinality(o.entities)>0
                   AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
                   AND EXISTS (SELECT FROM jsonb_array_elements(jsonb_build_array(
                       o.observation->'subject',o.observation->'object')) e
                       WHERE strpos(lower($3), lower(e->>'name'))>0
                          OR EXISTS (SELECT FROM jsonb_array_elements_text(e->'aliases') a
                                     WHERE strpos(lower($3), lower(a))>0))
                 ORDER BY m.created_at DESC LIMIT 40",
        )
        .bind(user.as_ref())
        .bind(scope)
        .bind(text)
        .fetch_all(&self.pool)
        .await?;
        Ok(known.into_iter().map(|Json(o)| o).collect())
    }

    pub(crate) async fn save_observations(
        &self,
        user: &UserKey,
        indexed: Vec<(MemoryRow, Option<Observation>)>,
        mode: ObservationWrite<'_>,
    ) -> Result<Vec<String>> {
        if indexed.is_empty() {
            return Ok(Vec::new());
        }

        let Some(space) = self.memory_space(user).await? else {
            return Ok(Vec::new());
        };
        let texts: Vec<_> = indexed
            .iter()
            .map(|(row, item)| item.as_ref().and_then(|o| o.search_text(row)))
            .collect();
        let inputs: Vec<_> = texts.iter().filter_map(Option::as_deref).collect();
        let vectors = if inputs.is_empty() {
            Vec::new()
        } else {
            self.embedding_for(user, async {
                Ok(space.store.embedder().embed_batch(&inputs).await?)
            })
            .await?
        };
        ensure!(
            vectors.len() == inputs.len()
                && vectors
                    .iter()
                    .all(|v| v.len() == space.store.embedder().dimensions()
                        && v.iter().all(|x| x.is_finite())),
            "invalid observation vectors"
        );
        let mut vectors = vectors.into_iter();
        let mut tx = self.pool.begin().await?;
        let mut saved = Vec::new();
        let reviewed = matches!(mode, ObservationWrite::Review(_));
        let replace = matches!(mode, ObservationWrite::Replace);

        for ((row, item), text) in indexed.into_iter().zip(texts) {
            let scope = row.scope.stored().unwrap_or_default();
            let entities = item.as_ref().map(Observation::ids).unwrap_or_default();
            let vector = text.and_then(|_| vectors.next()).map(Vector::from);
            // Lock only after model calls. An edit either wins this check or invalidates us.
            if let ObservationWrite::Review(request) = mode
                && !review_matches(&mut tx, user, request, &scope).await?
            {
                continue;
            }

            let result = sqlx::query(
                "INSERT INTO memory_observations(memory_id, scope, entities, observation, model, embedding, reviewed)
                 SELECT m.id, $4, $5, $6, $7, $8, $9 FROM memories m
                 JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
                 LEFT JOIN memory_meta s ON s.memory_id=m.id AND s.key='scope'
                 WHERE m.id=$2 AND m.content=$3 AND coalesce(s.value,'')=$4
                   AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now())) FOR UPDATE OF m
                 ON CONFLICT(memory_id) DO UPDATE SET model=excluded.model, embedding=excluded.embedding,
                     entities=excluded.entities, observation=excluded.observation,
                     reviewed=memory_observations.reviewed OR excluded.reviewed
                 WHERE excluded.reviewed OR ($10 AND NOT memory_observations.reviewed)
                   OR memory_observations.observation=excluded.observation")
                .bind(user.as_ref()).bind(&row.id).bind(&row.content).bind(scope)
                .bind(entities).bind(item.as_ref().map(Json)).bind(space.model.id).bind(vector).bind(reviewed).bind(replace)
                .execute(&mut *tx).await?;

            if result.rows_affected() == 1 {
                saved.push(row.id);
            }
        }

        tx.commit().await?;
        Ok(saved)
    }

    pub(crate) async fn memory_audit(&self, user: &UserKey) -> Result<MemoryAudit> {
        let rows: Vec<(String, String, Option<Json<Observation>>, bool)> = sqlx::query_as(
            "SELECT o.memory_id, o.scope, o.observation, o.reviewed FROM memory_observations o
             JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
             JOIN memories m ON m.id=o.memory_id
             WHERE (o.reviewed OR o.observation IS NOT NULL)
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
             ORDER BY m.created_at DESC, m.id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        let mut audit = MemoryAudit {
            links: Vec::new(),
            reviewed: Vec::new(),
        };

        for (id, scope, observation, reviewed) in rows {
            if reviewed {
                audit.reviewed.push(id.clone());
            }
            if let Some(Json(o)) = observation {
                audit.links.push(o.link(id, scope));
            }
        }

        Ok(audit)
    }

    /// Embed the revised label before the conditional write, outside any lock.
    pub(crate) async fn relabel_memory(
        &self,
        user: &UserKey,
        id: &str,
        previous: &str,
        predicate: &str,
    ) -> Result<bool> {
        let Some(row) = self.memories_by_ids(user, &[id.to_owned()]).await?.pop() else {
            return Ok(false);
        };
        let current: Option<Json<Observation>> = sqlx::query_scalar(
            "SELECT o.observation FROM memory_observations o
             JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
             WHERE o.memory_id=$2 AND o.observation->>'predicate'=$3",
        )
        .bind(user.as_ref())
        .bind(id)
        .bind(previous)
        .fetch_optional(&self.pool)
        .await?;
        let Some(Json(mut observation)) = current else {
            return Ok(false);
        };
        let before = serde_json::to_value(&observation)?;
        observation.relabel(predicate);
        let Some(space) = self.memory_space(user).await? else {
            return Ok(false);
        };
        let vector = match observation.search_text(&row) {
            Some(text) => Some(Vector::from(
                self.embedding_for(user, async {
                    Ok(space.store.embedder().embed(&text).await?)
                })
                .await?,
            )),
            None => None,
        };
        let changed = sqlx::query(
            "UPDATE memory_observations o SET observation=$5, embedding=$6, model=$7, reviewed=true
             FROM memories m, memory_meta u
             WHERE o.memory_id=$2 AND m.id=o.memory_id AND m.content=$3 AND o.observation=$4
             AND u.memory_id=m.id AND u.key='user' AND u.value=$1",
        )
        .bind(user.as_ref())
        .bind(id)
        .bind(row.content)
        .bind(before)
        .bind(Json(observation))
        .bind(vector)
        .bind(space.model.id)
        .execute(&self.pool)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Lock the mentions in stable order. Both identities must belong to this user,
    /// have the same kind and scope, and never be opposite ends of one relation.
    pub(crate) async fn merge_entities(
        &self,
        user: &UserKey,
        source: Uuid,
        target: Uuid,
    ) -> Result<bool> {
        if source == target {
            return Ok(false);
        }
        let mut tx = self.pool.begin().await?;
        let rows: Vec<(String, String, Json<Observation>)> = sqlx::query_as(
            "SELECT o.memory_id,o.scope,o.observation FROM memory_observations o
             JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
             WHERE o.entities && $2::uuid[] ORDER BY o.memory_id FOR UPDATE OF o",
        )
        .bind(user.as_ref())
        .bind([source, target].as_slice())
        .fetch_all(&mut *tx)
        .await?;
        let Some((_, scope, Json(first))) = rows.first() else {
            return Ok(false);
        };
        let kind = first.kind_of(source).or_else(|| first.kind_of(target));
        let mut seen_source = false;
        let mut seen_target = false;

        for (_, other, Json(o)) in &rows {
            let from = o.kind_of(source);
            let to = o.kind_of(target);

            if scope != other || from.or(to) != kind || (from.is_some() && to.is_some()) {
                return Ok(false);
            }

            seen_source |= from.is_some();
            seen_target |= to.is_some();
        }

        if !seen_source || !seen_target {
            return Ok(false);
        }

        for (id, _, Json(mut o)) in rows {
            o.merge_into(source, target);
            sqlx::query(
                "UPDATE memory_observations SET entities=$2, observation=$3, reviewed=true WHERE memory_id=$1",
            )
            .bind(id)
            .bind(o.ids())
            .bind(Json(o))
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(true)
    }

    pub(crate) async fn recall_vector(
        &self,
        user: &UserKey,
        text: &str,
    ) -> Result<Option<RecallVector>> {
        let Some(space) = self.memory_space(user).await? else {
            return Ok(None);
        };
        let embedding = self
            .embedding_for(user, async {
                Ok(space.store.embedder().embed(text).await?)
            })
            .await?;
        Ok(Some(RecallVector {
            model: space.model,
            embedding: embedding.into(),
        }))
    }

    /// Keep the better of the original and contextual matches. With seeds, rank only
    /// observations sharing a specific entity that also clear `floor`.
    pub(crate) async fn ranked_memories(
        &self,
        user: &UserKey,
        query: &RecallVector,
        candidates: Candidates<'_>,
        limit: usize,
    ) -> Result<Vec<Scored>> {
        let (floor, seeds, exclude): (_, &[String], &[String]) = match candidates {
            Candidates::Direct { floor } => (floor, &[], &[]),
            Candidates::Related { seeds: [], .. } => return Ok(Vec::new()),
            Candidates::Related { floor, seeds, seen } => (floor, seeds, seen),
        };
        let matches: Vec<(String, f64)> = sqlx::query_as(
            "SELECT m.id, least(v.embedding <-> $3, CASE WHEN o.model=$2 THEN o.embedding <-> $3 END) AS distance
             FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             JOIN memory_vectors v ON v.memory_id=m.id AND v.model=$2
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
               AND NOT (m.id=ANY($5))
               AND (cardinality($4::text[])=0 OR m.id IN (
                   WITH seed_entities AS (
                       SELECT DISTINCT seed.scope, entity_id
                       FROM memory_observations seed
                       JOIN memory_meta owner ON owner.memory_id=seed.memory_id AND owner.key='user' AND owner.value=$1
                       CROSS JOIN LATERAL unnest(seed.entities) AS entity_id
                       WHERE seed.memory_id=ANY($4)
                   ),
                   specific_entities AS (
                       SELECT se.scope, se.entity_id
                       FROM seed_entities se
                       JOIN memory_observations member ON member.scope=se.scope AND member.entities @> ARRAY[se.entity_id]
                       JOIN memory_meta mu ON mu.memory_id=member.memory_id AND mu.key='user' AND mu.value=$1
                       GROUP BY se.scope, se.entity_id
                       HAVING count(*) <= $7
                   )
                   SELECT neighbor.memory_id
                   FROM specific_entities se
                   JOIN memory_observations neighbor ON neighbor.scope=se.scope AND neighbor.entities @> ARRAY[se.entity_id]))
             ORDER BY distance, m.id LIMIT $6")
            .bind(user.as_ref())
            .bind(query.model.id)
            .bind(&query.embedding)
            .bind(seeds)
            .bind(exclude)
            .bind(i64::try_from(limit)?)
            .bind(MAX_RELATED_ENTITY_DEGREE)
            .fetch_all(&self.pool)
            .await?;
        let scores: HashMap<_, _> = matches
            .into_iter()
            .map(|(id, d)| (id, 1.0 - d as f32 / 2.0))
            .filter(|(_, score)| *score >= floor)
            .collect();
        let ids: Vec<_> = scores.keys().cloned().collect();
        let mut found: Vec<_> = self
            .memories_by_ids(user, &ids)
            .await?
            .into_iter()
            .map(|row| Scored {
                score: scores[&row.id],
                model: query.model,
                row,
            })
            .collect();
        found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.row.id.cmp(&b.row.id)));
        Ok(found)
    }

    /// Vector similarity scores of `ids` against `query`, taking the closer of the
    /// raw and observation embeddings.
    pub(crate) async fn vector_scores(
        &self,
        user: &UserKey,
        query: &RecallVector,
        ids: &[String],
    ) -> Result<HashMap<String, f32>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }

        let matches: Vec<(String, f64)> = sqlx::query_as(
            "SELECT m.id, least(v.embedding <-> $3, CASE WHEN o.model=$2 THEN o.embedding <-> $3 END) AS distance
             FROM memories m
             JOIN memory_meta u ON u.memory_id=m.id AND u.key='user' AND u.value=$1
             JOIN memory_vectors v ON v.memory_id=m.id AND v.model=$2
             LEFT JOIN memory_observations o ON o.memory_id=m.id
             WHERE m.id=ANY($4)
               AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))",
        )
        .bind(user.as_ref())
        .bind(query.model.id)
        .bind(&query.embedding)
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(matches
            .into_iter()
            .map(|(id, d)| (id, 1.0 - d as f32 / 2.0))
            .collect())
    }
}

/// Lock the fact before comparing its link. Even an unindexed fact can acquire
/// a link while the review form is open. Existing names must be local and live.
async fn review_matches(
    tx: &mut sqlx::PgConnection,
    user: &UserKey,
    request: &ReviewMemory,
    scope: &str,
) -> Result<bool> {
    let owned: Option<String> = sqlx::query_scalar(
        "SELECT m.id FROM memories m JOIN memory_meta u ON u.memory_id=m.id
         WHERE u.key='user' AND u.value=$1 AND m.id=$2 AND m.content=$3 FOR UPDATE OF m",
    )
    .bind(user.as_ref())
    .bind(&request.id)
    .bind(&request.content)
    .fetch_optional(&mut *tx)
    .await?;

    if owned.is_none() {
        return Ok(false);
    }

    let current: Option<Json<Observation>> = sqlx::query_scalar(
        "SELECT observation FROM memory_observations WHERE memory_id=$1 FOR UPDATE",
    )
    .bind(&request.id)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    let link = current.map(|Json(o)| o.link(request.id.clone(), scope.to_owned()));

    if link != request.previous {
        return Ok(false);
    }

    if let Some(relation) = &request.relation {
        for endpoint in relation.subject.iter().chain(&relation.object) {
            let Some(id) = endpoint.id else { continue };
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM memory_observations o
                 JOIN memory_meta u ON u.memory_id=o.memory_id AND u.key='user' AND u.value=$1
                 JOIN memories m ON m.id=o.memory_id
                 WHERE o.scope=$2 AND o.entities @> ARRAY[$3]::uuid[]
                   AND (m.expires_at IS NULL OR m.expires_at > extract(epoch FROM now()))
                   AND (o.observation->'subject' @> $4 OR o.observation->'object' @> $4))",
            )
            .bind(user.as_ref())
            .bind(scope)
            .bind(id)
            .bind(serde_json::json!({"id":id,"kind":endpoint.kind,"name":endpoint.name}))
            .fetch_one(&mut *tx)
            .await?;

            if !found {
                return Ok(false);
            }
        }
    }

    Ok(true)
}
