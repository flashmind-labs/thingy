//! Memories and skills.

use super::{ApiError, Reply, found};
use crate::{
    account::user::Recall,
    api::router::Cx,
    memory::{
        memories::mentioned_span,
        profile,
        provider::{MemoryBackendError, UnsupportedMemoryOperation},
        skills,
    },
    protocol::*,
    store::{Scope, SkillPatch, SkillRow},
};
use chrono::{DateTime, SecondsFormat, Utc};
use std::collections::HashMap;
use uuid::Uuid;

pub(super) fn memory_err(error: anyhow::Error) -> ApiError {
    if let Some(unsupported) = error.downcast_ref::<UnsupportedMemoryOperation>() {
        return ApiError::bad_request(unsupported.to_string());
    }

    if let Some(backend) = error.downcast_ref::<MemoryBackendError>() {
        return ApiError::bad_request(backend.to_string());
    }

    ApiError::from(error)
}

pub(super) async fn get_memory_backend(
    cx: Cx,
    _: GetMemoryBackend,
) -> Reply<MemoryBackendSettings> {
    cx.user.memory_backend_settings().await
}

pub(super) async fn set_memory_backend(
    cx: Cx,
    req: SetMemoryBackend,
) -> Reply<MemoryBackendSettings> {
    cx.user.set_memory_backend(req).await
}

pub(super) async fn export_memories(cx: Cx, _: ExportMemories) -> Reply<MemoryExport> {
    cx.user.export_memories().await
}

pub(super) async fn import_memories(
    cx: Cx,
    ImportMemories { memories }: ImportMemories,
) -> Reply<MemoryImportReport> {
    cx.user.import_memories(memories).await
}

pub(super) async fn copy_memories_from_backend(
    cx: Cx,
    CopyMemoriesFromBackend { source }: CopyMemoriesFromBackend,
) -> Reply<MemoryImportReport> {
    cx.user.copy_memories_from_backend(source).await
}

pub(super) async fn list_memories(cx: Cx, _: ListMemories) -> Reply<Vec<Memory>> {
    cx.user.list_memories().await.map_err(memory_err)
}

pub(super) async fn preview_memories(
    cx: Cx,
    PreviewMemories { draft }: PreviewMemories,
) -> Reply<Vec<String>> {
    let recall = Recall {
        message: &draft,
        with_context: "",
        span: mentioned_span(&draft, Utc::now(), cx.user.zone().await),
        chat: None,
        compacted: None,
        has_prior_turns: false,
    };
    let matches = cx.user.prompt_memories(&recall).await.map_err(memory_err)?;

    Ok(matches
        .into_iter()
        .take(4)
        .map(|hit| hit.row.content)
        .collect())
}

pub(super) async fn list_memory_reads(cx: Cx, _: ListMemoryReads) -> Reply<Vec<MemoryRead>> {
    if !cx
        .user
        .memory_capabilities()
        .await
        .map_err(memory_err)?
        .native_background_sweeps
    {
        return Ok(Vec::new());
    }

    let (rows, servers) =
        tokio::try_join!(cx.user.memory_rows(), cx.user.mcp_servers()).map_err(memory_err)?;
    Ok(profile::memory_reads(&rows, &servers))
}

/// A memory about a machine whose node row is gone has no name.
pub(super) async fn list_memory_scopes(cx: Cx, _: ListMemoryScopes) -> Reply<Vec<ScopedMemory>> {
    let rows = cx.user.memory_rows().await.map_err(memory_err)?;
    let machines = rows
        .iter()
        .any(|row| matches!(row.scope, Scope::Machine(_)));
    let names: HashMap<String, String> = if machines {
        cx.user
            .nodes()
            .await?
            .into_iter()
            .map(|node| (node.endpoint, node.name))
            .collect()
    } else {
        HashMap::new()
    };
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let scope = match row.scope {
                Scope::User => return None,
                Scope::Machine(key) => {
                    let id = key.to_string();
                    MemoryScope::Machine {
                        name: names.get(&id).cloned(),
                        id,
                    }
                }
                Scope::Project(name) => MemoryScope::Project { name },
                Scope::Account(app) => MemoryScope::Account { app },
            };
            Some(ScopedMemory { id: row.id, scope })
        })
        .collect())
}

pub(super) async fn list_memory_history(cx: Cx, _: ListMemoryHistory) -> Reply<Vec<MemoryVersion>> {
    Ok(cx
        .user
        .all_memory_history()
        .await
        .map_err(memory_err)?
        .into_iter()
        .map(MemoryVersion::from)
        .collect())
}

pub(super) async fn delete_memory(cx: Cx, DeleteMemory { id }: DeleteMemory) -> Reply<()> {
    found(cx.user.forget(&id).await.map_err(memory_err)?)
}

/// The new text is embedded on the next lookup.
pub(super) async fn update_memory(cx: Cx, UpdateMemory { id, content }: UpdateMemory) -> Reply<()> {
    let content = content.trim();

    if content.is_empty() || content.len() > 4000 {
        return Err(ApiError::bad_request("memory text must be 1 to 4000 bytes"));
    }

    found(
        cx.user
            .edit_memory(&id, content)
            .await
            .map_err(memory_err)?,
    )
}

pub(super) async fn clear_memories(cx: Cx, _: ClearMemories) -> Reply<u64> {
    cx.user.forget_all().await.map_err(memory_err)
}

fn skill_view(row: SkillRow) -> Skill {
    let time = |at: DateTime<Utc>| at.to_rfc3339_opts(SecondsFormat::Secs, true);
    Skill {
        id: row.id.to_string(),
        name: row.name,
        description: row.description,
        body: row.body,
        group_id: None,
        group_name: None,
        enabled: row.enabled,
        uses: u32::try_from(row.uses).unwrap_or(0),
        last_used: row.last_used.map(time),
        updated_at: time(row.updated_at),
        edited: row.edited,
        can_undo: row.can_undo,
        retired_at: row.retired_at.map(time),
    }
}

fn skill_id(id: &str) -> Result<Uuid, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound {})
}

/// `text` trimmed, refused when empty or longer than `max` characters.
fn skill_text<'a>(text: &'a str, what: &str, max: usize) -> Result<&'a str, ApiError> {
    let text = text.trim();

    if text.is_empty() || text.chars().count() > max {
        return Err(ApiError::bad_request(format!(
            "a skill's {what} must be 1 to {max} characters"
        )));
    }

    Ok(text)
}

pub(super) async fn list_skills(cx: Cx, _: ListSkills) -> Reply<Vec<Skill>> {
    Ok(cx
        .user
        .visible_skills()
        .await?
        .into_iter()
        .map(skill_view)
        .collect())
}

pub(super) async fn update_skill(cx: Cx, req: UpdateSkill) -> Reply<Skill> {
    let id = skill_id(&req.id)?;
    let name = req
        .name
        .as_deref()
        .map(|name| skill_text(name, "name", skills::NAME_MAX))
        .transpose()?;

    if name.is_some_and(|name| skills::builtin(name).is_some()) {
        return Err(ApiError::Conflict {
            message: "that name is reserved for a built-in skill".into(),
        });
    }
    let description = req
        .description
        .as_deref()
        .map(|text| skill_text(text, "description", skills::DESCRIPTION_MAX))
        .transpose()?;
    let body = req.body.as_deref().map(str::trim);

    if body.is_some_and(|body| body.is_empty() || body.len() > skills::BODY_MAX) {
        return Err(ApiError::bad_request(format!(
            "a skill's text must be 1 to {} bytes",
            skills::BODY_MAX
        )));
    }

    let change = SkillPatch {
        name,
        description,
        body,
        enabled: req.enabled,
    };

    match cx.user.edit_skill(id, change).await {
        Ok(Some(row)) => Ok(skill_view(row)),
        Ok(None) => Err(ApiError::NotFound {}),
        Err(error) if is_unique_violation(&error) => Err(ApiError::Conflict {
            message: "there is already a skill with that name".into(),
        }),
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn delete_skill(cx: Cx, DeleteSkill { id }: DeleteSkill) -> Reply<()> {
    found(cx.user.delete_skill(skill_id(&id)?).await?)
}

pub(super) async fn undo_skill(cx: Cx, UndoSkill { id }: UndoSkill) -> Reply<Skill> {
    match cx.user.undo_skill(skill_id(&id)?).await {
        Ok(Some(row)) => Ok(skill_view(row)),
        Ok(None) => Err(ApiError::NotFound {}),
        Err(error) if is_unique_violation(&error) => Err(ApiError::Conflict {
            message: "another skill has the name this one had".into(),
        }),
        Err(error) => Err(error.into()),
    }
}

/// Whether `error` is the database refusing a second row with the same key.
fn is_unique_violation(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<sqlx::Error>(),
        Some(sqlx::Error::Database(error)) if error.is_unique_violation()
    )
}

/// The embedding models the caller's memories can be in, and how a move is going.
pub(super) async fn get_embedding_settings(
    cx: Cx,
    _: GetEmbeddingSettings,
) -> Reply<EmbeddingSettings> {
    cx.user.embedding_settings().await.map_err(memory_err)
}

/// Picks the caller's embedding model and starts moving their memories to it.
pub(super) async fn set_embedding_model(
    cx: Cx,
    SetEmbeddingModel { model }: SetEmbeddingModel,
) -> Reply<EmbeddingSettings> {
    let settings = cx.user.embedding_settings().await.map_err(memory_err)?;

    if let Some(model) = &model
        && !settings.models.iter().any(|choice| choice.id == *model)
    {
        return Err(ApiError::bad_request(format!(
            "{model} is not a model this server embeds with"
        )));
    }

    if settings
        .moving
        .as_ref()
        .is_some_and(|moving| moving.error.is_none())
    {
        return Err(ApiError::bad_request(
            "memories are still moving to another model",
        ));
    }

    cx.user
        .set_embedding_model(model.as_deref())
        .await
        .map_err(memory_err)?;
    cx.user.embedding_settings().await.map_err(memory_err)
}

/// Starts the caller's failed move again.
pub(super) async fn retry_embedding_move(
    cx: Cx,
    _: RetryEmbeddingMove,
) -> Reply<EmbeddingSettings> {
    cx.user.retry_embedding_move().await.map_err(memory_err)?;
    cx.user.embedding_settings().await.map_err(memory_err)
}

pub(super) async fn list_memory_graph(cx: Cx, _: ListMemoryGraph) -> Reply<Vec<MemoryLink>> {
    cx.user.memory_graph().await.map_err(memory_err)
}

pub(super) async fn update_memory_relation(cx: Cx, req: UpdateMemoryRelation) -> Reply<()> {
    let label = req.predicate.trim();

    if label.is_empty()
        || label.chars().count() > crate::memory::memories::graph::MAX_TOPIC
        || label.contains(char::is_control)
    {
        return Err(ApiError::bad_request(
            "Use a single line of up to 120 characters.",
        ));
    }

    if !cx
        .user
        .relabel_memory(&req.id, &req.previous, label)
        .await
        .map_err(memory_err)?
    {
        return Err(ApiError::Conflict {
            message: "This memory changed. Refresh the graph and try again.".into(),
        });
    }

    Ok(())
}

pub(super) async fn merge_memory_entities(cx: Cx, req: MergeMemoryEntities) -> Reply<()> {
    if !cx
        .user
        .merge_entities(req.source, req.target)
        .await
        .map_err(memory_err)?
    {
        return Err(ApiError::Conflict{message:"These entities cannot be merged. Refresh and choose two separate entries of the same type and scope.".into()});
    }

    Ok(())
}

pub(super) async fn list_memory_audit(cx: Cx, _: ListMemoryAudit) -> Reply<MemoryAudit> {
    cx.user.memory_audit().await.map_err(memory_err)
}

pub(super) async fn review_memory(cx: Cx, req: ReviewMemory) -> Reply<Option<MemoryLink>> {
    cx.user.review_memory(&req).await
}

pub(super) async fn build_memory_relations(
    cx: Cx,
    req: BuildMemoryRelations,
) -> Reply<Vec<String>> {
    if !(1..=16).contains(&req.ids.len()) {
        return Err(ApiError::bad_request("Choose 1 to 16 memories per batch."));
    }
    cx.user
        .build_relations(&cx.app, &req.ids)
        .await
        .map_err(memory_err)
}

pub(super) async fn list_memory_improvements(
    cx: Cx,
    _: ListMemoryImprovements,
) -> Reply<Vec<MemoryImprovement>> {
    cx.user.memory_improvements().await.map_err(memory_err)
}

pub(super) async fn start_memory_improvement(
    cx: Cx,
    req: StartMemoryImprovement,
) -> Reply<MemoryImprovement> {
    cx.user.start_improvement(&req.ids, req.sources).await
}

pub(super) async fn pause_memory_improvement(
    cx: Cx,
    req: PauseMemoryImprovement,
) -> Reply<MemoryImprovement> {
    cx.user.pause_improvement(req.id, req.paused).await
}

pub(super) async fn undo_memory_improvement(
    cx: Cx,
    UndoMemoryImprovement { id }: UndoMemoryImprovement,
) -> Reply<MemoryImprovement> {
    cx.user.undo_improvement(id).await
}
