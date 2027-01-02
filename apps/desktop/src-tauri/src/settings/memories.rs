//! Memories, as the window's Memories view lists, edits and clears them,
//! with what each is about and the reads that added them.

use crate::{
    center::view_cache::{View, ViewCache, cache_view},
    error::{DesktopError, Result},
    thingy::{Service, Thingy},
};
use serde::{Deserialize, Serialize};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use thingy_desktop_core::{
    chat::files,
    error::{known, worded},
};
use thingy_proto::{
    ClearMemories, CopyMemoriesFromBackend, DeleteMemory, ExportMemories, ExportedMemory,
    GetMemoryBackend, GetRecallSensitivity, ImportMemories, ListMemoryAudit, ListMemoryGraph,
    ListMemoryHistory, ListMemoryImprovements, ListMemoryReads, MemoryAudit, MemoryBackendKind,
    MemoryBackendSettings, MemoryExport, MemoryImportReport, MemoryImprovement, MemoryLink,
    MemoryRead, MemoryVersion, MergeMemoryEntities, PauseMemoryImprovement, PreviewMemories,
    RecallSensitivity, SecretText, SetMemoryBackend, SetRecallSensitivity, StartMemoryImprovement,
    UndoMemoryImprovement, UpdateMemory, UpdateMemoryRelation,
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

/// Scope the snapshot to this device and server without storing the server URL.
fn progress_scope(thingy: &Thingy) -> Option<u64> {
    if !thingy.linked() {
        return None;
    }

    let mut hash = DefaultHasher::new();
    thingy.id().hash(&mut hash);
    thingy.address()?.address.hash(&mut hash);
    Some(hash.finish())
}

#[derive(Serialize, Deserialize)]
struct SavedProgress {
    scope: u64,
    runs: Vec<MemoryImprovement>,
}

impl SavedProgress {
    fn load(views: &ViewCache, scope: u64) -> Vec<MemoryImprovement> {
        views
            .get(View::MemoryProgress)
            .and_then(|value| serde_json::from_value::<Self>(value).ok())
            .filter(|saved| saved.scope == scope)
            .map(|saved| saved.runs)
            .unwrap_or_default()
    }

    fn save(views: &Arc<ViewCache>, scope: u64, mut runs: Vec<MemoryImprovement>) {
        for run in &mut runs {
            run.activity.clear();
        }

        cache_view(views, View::MemoryProgress, &Self { scope, runs });
    }
}

#[tauri::command]
pub fn cached_memory_improvements(
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
) -> Vec<MemoryImprovement> {
    progress_scope(&thingy)
        .map(|scope| SavedProgress::load(&views, scope))
        .unwrap_or_default()
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusFailure {
    Unavailable,
    Disconnected,
}

#[tauri::command]
pub async fn list_memory_improvements(
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
) -> std::result::Result<Option<Vec<MemoryImprovement>>, StatusFailure> {
    let scope = progress_scope(&thingy);
    let reports = known(
        thingy
            .call_within(ListMemoryImprovements {}, Duration::from_secs(5))
            .await,
    )
    .map_err(|error| match error {
        DesktopError::Api(_) | DesktopError::Unlinked | DesktopError::Revoked => {
            StatusFailure::Unavailable
        }
        _ => StatusFailure::Disconnected,
    })?;

    if let (Some(scope), Some(runs)) = (scope, &reports)
        && progress_scope(&thingy) == Some(scope)
    {
        SavedProgress::save(&views, scope, runs.clone());
    }

    Ok(reports)
}

fn remember_change(
    views: &Arc<ViewCache>,
    thingy: &Thingy,
    scope: Option<u64>,
    run: &MemoryImprovement,
) {
    if let Some(scope) = scope
        && progress_scope(thingy) == Some(scope)
    {
        let mut runs = SavedProgress::load(views, scope);
        runs.retain(|saved| saved.id != run.id);
        runs.insert(0, run.clone());
        runs.truncate(12);
        SavedProgress::save(views, scope, runs);
    }
}

#[tauri::command]
pub async fn start_memory_improvement(
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
    ids: Vec<String>,
    sources: bool,
) -> Result<MemoryImprovement> {
    let scope = progress_scope(&thingy);
    let run = thingy.call(StartMemoryImprovement { ids, sources }).await?;
    remember_change(&views, &thingy, scope, &run);
    Ok(run)
}

#[tauri::command]
pub async fn pause_memory_improvement(
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
    id: Uuid,
    paused: bool,
) -> Result<MemoryImprovement> {
    let scope = progress_scope(&thingy);
    let run = thingy.call(PauseMemoryImprovement { id, paused }).await?;
    remember_change(&views, &thingy, scope, &run);
    Ok(run)
}

#[tauri::command]
pub async fn undo_memory_improvement(
    thingy: Service<'_>,
    views: State<'_, Arc<ViewCache>>,
    id: Uuid,
) -> Result<MemoryImprovement> {
    let scope = progress_scope(&thingy);
    let run = thingy.call(UndoMemoryImprovement { id }).await?;
    remember_change(&views, &thingy, scope, &run);
    Ok(run)
}

#[tauri::command]
pub async fn suggest_prompts(thingy: Service<'_>) -> Result<thingy_proto::PromptSuggestions> {
    thingy
        .call(thingy_proto::SuggestPrompts { refresh: false })
        .await
}

#[tauri::command]
pub async fn preview_memories(thingy: Service<'_>, draft: String) -> Result<Vec<String>> {
    thingy.call(PreviewMemories { draft }).await
}

/// How closely a memory must match before automatic recall includes it;
/// `None` from a server too old to say.
#[tauri::command]
pub async fn recall_sensitivity(thingy: Service<'_>) -> Result<Option<RecallSensitivity>> {
    known(thingy.call(GetRecallSensitivity {}).await)
}

/// Saves how closely a memory must match before automatic recall includes it.
#[tauri::command]
pub async fn set_recall_sensitivity(
    thingy: Service<'_>,
    sensitivity: RecallSensitivity,
) -> Result<RecallSensitivity> {
    worded(thingy.call(SetRecallSensitivity { sensitivity }).await)
}

#[derive(Serialize)]
pub struct SavedMemoryExport {
    pub path: String,
    pub backend: MemoryBackendKind,
    pub count: usize,
}

#[tauri::command]
pub async fn get_memory_backend(thingy: Service<'_>) -> Result<MemoryBackendSettings> {
    thingy.call(GetMemoryBackend {}).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn set_memory_backend(
    thingy: Service<'_>,
    backend: MemoryBackendKind,
    honcho_base_url: Option<String>,
    honcho_workspace_prefix: Option<String>,
    honcho_save_messages: Option<bool>,
    honcho_timeout_ms: Option<u32>,
    honcho_max_cosine_distance: Option<f64>,
    api_key: Option<String>,
    clear_api_key: Option<bool>,
) -> Result<MemoryBackendSettings> {
    thingy
        .call(SetMemoryBackend {
            backend,
            honcho_base_url,
            honcho_workspace_prefix,
            honcho_save_messages,
            honcho_timeout_ms,
            honcho_max_cosine_distance,
            api_key: api_key.map(SecretText::new),
            clear_api_key: clear_api_key.unwrap_or(false),
        })
        .await
}

#[tauri::command]
pub async fn export_memories(thingy: Service<'_>) -> Result<MemoryExport> {
    thingy.call(ExportMemories {}).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_memory_export(
    app: AppHandle,
    thingy: Service<'_>,
    today: String,
) -> Result<SavedMemoryExport> {
    let bundle = thingy.call(ExportMemories {}).await?;
    let count = bundle.memories.len();
    let backend = bundle.backend;
    let backend_tag = match backend {
        MemoryBackendKind::Honcho => "honcho",
        MemoryBackendKind::Hindsight => "hindsight",
        MemoryBackendKind::Native | MemoryBackendKind::Unknown => "native",
    };
    let day: String = today
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(16)
        .collect();
    let filename = if day.is_empty() {
        format!("thingy-memories-{backend_tag}.json")
    } else {
        format!("thingy-memories-{backend_tag}-{day}.json")
    };
    let mut bytes = serde_json::to_vec_pretty(&bundle).map_err(anyhow::Error::from)?;
    bytes.push(b'\n');
    let downloads = app.path().download_dir().map_err(anyhow::Error::from)?;
    let target_name = filename.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        files::save_download(&downloads, &target_name, Some("application/json"), &bytes)
    })
    .await
    .map_err(anyhow::Error::from)??;
    let display_path = saved
        .file_name()
        .and_then(|n| n.to_str())
        .map(|name| format!("Downloads/{name}"))
        .unwrap_or(filename);
    Ok(SavedMemoryExport {
        path: display_path,
        backend,
        count,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn import_memories(
    thingy: Service<'_>,
    memories: Vec<ExportedMemory>,
) -> Result<MemoryImportReport> {
    thingy.call(ImportMemories { memories }).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn copy_memories_from_backend(
    thingy: Service<'_>,
    source: MemoryBackendKind,
) -> Result<MemoryImportReport> {
    thingy.call(CopyMemoriesFromBackend { source }).await
}
