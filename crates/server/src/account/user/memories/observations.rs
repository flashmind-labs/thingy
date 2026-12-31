//! A keeper can edit one inspected memory. A background run can only annotate its batch.
use super::User;
use crate::protocol::{AgentAction, AgentName};
use crate::{app::App, memory::memories::graph::Batch};
use crate::{
    memory::memories::graph::Observation,
    protocol::{ApiError, MemoryAudit, MemoryLink, ReviewMemory},
    store::{MemoryRow, ObservationWrite},
};
use anyhow::{Result, ensure};
use std::sync::Arc;
use uuid::Uuid;

impl User {
    pub(crate) async fn memory_graph(&self) -> Result<Vec<MemoryLink>> {
        Ok(self.memory_audit().await?.links)
    }

    pub(crate) async fn memory_audit(&self) -> Result<MemoryAudit> {
        self.require_entity_graph("memory graph and audit").await?;
        self.store.memory_audit(&self.key).await
    }

    pub(crate) async fn review_memory(
        &self,
        request: &ReviewMemory,
    ) -> Result<Option<MemoryLink>, ApiError> {
        self.require_entity_graph("memory audit review")
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let conflict = || ApiError::Conflict {
            message: "This memory or one of its connections changed. Refresh and try again.".into(),
        };
        let row = self
            .memories_by_ids(std::slice::from_ref(&request.id))
            .await?
            .pop()
            .filter(|row| !row.kind.is_episode() && row.content == request.content)
            .ok_or_else(conflict)?;
        let scope = row.scope.stored().unwrap_or_default();
        let mut observation = request
            .relation
            .clone()
            .map(Observation::try_from)
            .transpose()
            .map_err(|error| ApiError::bad_request(error.to_string()))?;

        if let (Some(item), Some(previous)) = (&mut observation, &request.previous) {
            item.keep_aliases(previous);
        }

        let saved = self
            .store
            .save_observations(
                &self.key,
                vec![(row, observation.clone())],
                ObservationWrite::Review(request),
            )
            .await?;
        if saved.is_empty() {
            return Err(conflict());
        }
        self.store.stale_profile_curation(&self.key).await?;

        Ok(observation.map(|o| o.link(request.id.clone(), scope)))
    }

    pub(crate) async fn relabel_memory(
        &self,
        id: &str,
        previous: &str,
        predicate: &str,
    ) -> Result<bool> {
        self.require_entity_graph("memory relation editing").await?;
        let relabeled = self
            .store
            .relabel_memory(&self.key, id, previous, predicate)
            .await?;

        if relabeled {
            self.store.stale_profile_curation(&self.key).await?;
        }

        Ok(relabeled)
    }

    pub(crate) async fn merge_entities(&self, source: Uuid, target: Uuid) -> Result<bool> {
        self.require_entity_graph("memory entity merging").await?;
        let merged = self.store.merge_entities(&self.key, source, target).await?;

        if merged {
            self.remap_person_entity(source, target).await?;
            self.store.stale_profile_curation(&self.key).await?;
        }

        Ok(merged)
    }

    pub(crate) async fn index_observations(&self, app: &App) -> Result<usize> {
        self.require_entity_graph("memory relation indexing")
            .await?;
        let (refreshed, rows) = self.store.observation_batch(&self.key).await?;

        if rows.is_empty() {
            return Ok(refreshed);
        }

        let saved = self
            .automatic_improvement(app, rows)
            .await?
            .unwrap_or_default();
        Ok(refreshed + saved)
    }

    pub(crate) async fn build_relations(&self, app: &App, ids: &[String]) -> Result<Vec<String>> {
        self.require_entity_graph("memory relation indexing")
            .await?;
        ensure!((1..=16).contains(&ids.len()), "invalid batch size");
        let rows = self.memories_by_ids(ids).await?;
        let Some(first) = rows.first() else {
            return Ok(Vec::new());
        };
        ensure!(
            rows.iter()
                .all(|row| row.scope == first.scope && !row.kind.is_episode()),
            "choose facts from one scope"
        );

        self.annotate_batch(app, rows, ObservationWrite::Replace)
            .await
    }

    /// Keeps that the relation indexer saved `count` memories.
    pub(super) async fn note_indexed(&self, count: usize) {
        if count == 0 {
            return;
        }

        let detail = format!("{count} indexed");
        self.note(
            AgentName::RelationIndexer,
            AgentAction::RelationsIndexed,
            None,
            Some(&detail),
        )
        .await;
    }

    async fn annotate_batch(
        &self,
        app: &App,
        rows: Vec<MemoryRow>,
        mode: ObservationWrite<'_>,
    ) -> Result<Vec<String>> {
        let known = self.store.known_observations(&self.key, &rows).await?;
        let batch = Arc::new(Batch::new(rows, known)?);
        let result = app
            .annotate_memories(self.id(), batch.clone(), &self.stopped, Vec::new())
            .await;
        // Keep valid calls even if a later call timed out. Unvisited rows stay pending.
        let saved = self
            .store
            .save_observations(&self.key, batch.take_edits(), mode)
            .await?;
        if saved.is_empty() {
            result?;
        } else {
            self.note_indexed(saved.len()).await;
        }
        Ok(saved)
    }

    pub(crate) async fn inspect_memory(&self, id: &str) -> Result<Batch> {
        let rows = self.memories_by_ids(&[id.to_owned()]).await?;
        ensure!(
            rows.first().is_some_and(|r| !r.kind.is_episode()),
            "memory not found or is an action log"
        );
        let known = self.store.known_observations(&self.key, &rows).await?;
        Batch::new(rows, known)
    }

    pub(crate) async fn apply_observation(
        &self,
        batch: &Batch,
    ) -> Result<Vec<(Uuid, String, String)>> {
        let edits = batch.take_edits();
        let entities: Vec<(Uuid, String, String)> = edits
            .iter()
            .filter_map(|(_, item)| item.as_ref())
            .flat_map(Observation::entity_refs)
            .collect();
        let saved = self
            .store
            .save_observations(&self.key, edits, ObservationWrite::Replace)
            .await?;
        ensure!(
            saved.len() == 1,
            "memory changed or disappeared, inspect it again"
        );
        self.store.stale_profile_curation(&self.key).await?;
        Ok(entities)
    }
}
