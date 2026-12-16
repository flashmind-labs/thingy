//! Memories, as the window's Memories view lists, edits and clears them,
//! with what each is about and the reads that added them.

use crate::{error::Result, thingy::Service};
use thingy_proto::{ClearMemories, DeleteMemory, ListMemoryReads, MemoryRead, UpdateMemory};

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
