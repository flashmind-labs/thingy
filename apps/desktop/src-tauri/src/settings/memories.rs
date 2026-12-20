//! Memories, as the window's Memories view lists, edits and clears them,
//! with what each is about and the reads that added them.

use crate::{error::Result, thingy::Service};
use thingy_proto::{
    BuildMemoryRelations, ClearMemories, DeleteMemory, ListMemoryAudit, ListMemoryGraph,
    ListMemoryHistory, ListMemoryReads, MemoryAudit, MemoryLink, MemoryRead, MemoryVersion,
    MergeMemoryEntities, ReviewMemory, UpdateMemory, UpdateMemoryRelation,
};
use uuid::Uuid;

use thingy_desktop_core::settings::memories::{MemoryScopeView, MemoryView};

#[tauri::command]
pub async fn list_memories(thingy: Service<'_>) -> Result<Vec<MemoryView>> {
    thingy.list_memories().await
}

/// What each memory that is not about the user is about. A memory missing
/// here is about the user.
#[tauri::command]
pub async fn list_memory_scopes(thingy: Service<'_>) -> Result<Vec<MemoryScopeView>> {
    thingy.list_memory_scopes().await
}

/// The reads of mail and calendars that added or confirmed memories, newest
/// first.
#[tauri::command]
pub async fn list_memory_reads(thingy: Service<'_>) -> Result<Vec<MemoryRead>> {
    thingy.call(ListMemoryReads {}).await
}

/// Earlier versions of memories and forgotten memories, newest replaced
/// first.
#[tauri::command]
pub async fn list_memory_history(thingy: Service<'_>) -> Result<Vec<MemoryVersion>> {
    thingy.call(ListMemoryHistory {}).await
}

#[tauri::command]
pub async fn update_memory(thingy: Service<'_>, id: String, content: String) -> Result<()> {
    thingy.call(UpdateMemory { id, content }).await
}

#[tauri::command]
pub async fn delete_memory(thingy: Service<'_>, id: String) -> Result<()> {
    thingy.call(DeleteMemory { id }).await
}

#[tauri::command]
pub async fn clear_memories(thingy: Service<'_>) -> Result<u64> {
    thingy.call(ClearMemories {}).await
}

#[tauri::command]
pub async fn list_memory_graph(thingy: Service<'_>) -> Result<Vec<MemoryLink>> {
    thingy.call(ListMemoryGraph {}).await
}

#[tauri::command]
pub async fn update_memory_relation(
    thingy: Service<'_>,
    id: String,
    previous: String,
    predicate: String,
) -> Result<()> {
    thingy
        .call(UpdateMemoryRelation {
            id,
            previous,
            predicate,
        })
        .await
}

#[tauri::command]
pub async fn merge_memory_entities(thingy: Service<'_>, source: Uuid, target: Uuid) -> Result<()> {
    thingy.call(MergeMemoryEntities { source, target }).await
}

#[tauri::command]
pub async fn list_memory_audit(thingy: Service<'_>) -> Result<MemoryAudit> {
    thingy.call(ListMemoryAudit {}).await
}

#[tauri::command]
pub async fn review_memory(
    thingy: Service<'_>,
    review: ReviewMemory,
) -> Result<Option<MemoryLink>> {
    thingy.call(review).await
}

#[tauri::command]
pub async fn build_memory_relations(thingy: Service<'_>, ids: Vec<String>) -> Result<Vec<String>> {
    thingy.call(BuildMemoryRelations { ids }).await
}
