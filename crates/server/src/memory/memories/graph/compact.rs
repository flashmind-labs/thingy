//! Unified memory cluster compaction tools: fold related fragments into one subject card,
//! update or classify kept memories, prune low-value clutter, or mark clean rows unchanged.

use super::{Batch, Entity, Identity, MAX_TOPIC, Observation, tools::entity_schema};
use crate::{
    lock,
    memory::memories::{
        curation::{current, merged_days, validity},
        days,
        did::redact,
        local_hour,
    },
    protocol::{ImprovementEvent, MemorySource},
    store::{MEMORY_CATEGORIES, MemoryKind, MemoryRow, Scope, UNFILED, Validity},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use chrono_tz::Tz;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    sync::Arc,
};

const MAX_ID: usize = 100;
const MAX_CARD_CHARS: usize = 1000;
const MAX_REASON_CHARS: usize = 200;
const MAX_BATCH_IDS: usize = 40;

const COMPACT_KINDS: &[&str] = &[
    "fact",
    "preference",
    "person",
    "plan",
    "event",
    "action",
    "decision",
    "summary",
];

#[derive(Clone, Debug)]
pub(crate) struct ClusterItem {
    pub row: MemoryRow,
    pub recalls: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct KeptMemory {
    pub content: String,
    pub category: String,
    pub source: MemorySource,
    pub kind: MemoryKind,
    pub valid: Validity,
    pub core: bool,
    pub observation: Option<Observation>,
}

#[derive(Clone, Debug)]
pub(crate) enum CompactOp {
    /// Update `row` (and fold `dropped` into its history when non-empty).
    Save {
        row: Box<MemoryRow>,
        kept: Box<KeptMemory>,
        dropped: Vec<MemoryRow>,
    },
    /// Retire `row` into `history_of` with `forgotten = reason`.
    Prune { row: Box<MemoryRow>, reason: String },
    /// Reviewed as clean with no data or observation changes.
    Unchanged { row: Box<MemoryRow> },
}

impl CompactOp {
    pub(crate) fn covered_ids(&self) -> Vec<&str> {
        match self {
            Self::Save { row, dropped, .. } => std::iter::once(row.id.as_str())
                .chain(dropped.iter().map(|d| d.id.as_str()))
                .collect(),
            Self::Prune { row, .. } | Self::Unchanged { row } => vec![row.id.as_str()],
        }
    }
}

pub(crate) fn format_cluster_task(
    items: &[ClusterItem],
    known: &[Observation],
    today: NaiveDate,
    zone: Tz,
    ids: &mut HashMap<i32, Identity>,
) -> Result<String> {
    let mut task = String::new();
    writeln!(task, "Today: {}", today.format("%Y-%m-%d"))?;

    if let Some(first) = items.first() {
        let scope_label = match &first.row.scope {
            Scope::User => "user (personal memories; core profile flags allowed)".to_owned(),
            other => format!(
                "{} (scoped memories; leave core out)",
                other.stored().unwrap_or_default()
            ),
        };
        writeln!(task, "Scope: {scope_label}")?;
    }

    writeln!(task, "\nExisting entity references (positive):")?;
    let mut any_known = false;

    for observation in known {
        for entity in observation.entities() {
            if ids.values().any(|known| known.id == entity.id) {
                continue;
            }
            let Ok(next_id) = i32::try_from(ids.len() + 1) else {
                break;
            };
            if next_id > super::MAX_KNOWN {
                break;
            }
            any_known = true;
            ids.insert(
                next_id,
                Identity {
                    id: entity.id,
                    kind: entity.kind,
                    names: entity.names().collect(),
                },
            );
            writeln!(
                task,
                "{next_id}. {} {} (aliases: {}) - {}",
                entity.kind,
                entity.name,
                entity.aliases.join(", "),
                observation.predicate
            )?;
        }
    }

    if !any_known {
        writeln!(task, "(none)")?;
    }

    writeln!(task, "\nMemories in this cluster ({}):", items.len())?;

    for item in items {
        let row = &item.row;
        let age_days = (today - row.at.with_timezone(&zone).date_naive())
            .num_days()
            .max(0);
        let status = if row.valid.ended(today) {
            ", over"
        } else if current(&row.valid, today) {
            ", holds now"
        } else {
            ""
        };
        let core = if row.core { ", core" } else { "" };
        write!(
            task,
            "- {} [{}, {}, {}, saved {}, age {}d, recalls {}]{}{status}{core}: {}",
            row.id,
            row.kind,
            row.category,
            row.source.as_ref(),
            local_hour(row.at, zone),
            age_days,
            item.recalls,
            days(&row.valid),
            row.content
        )?;

        if let Some(quote) = row.origin.as_ref().and_then(|o| o.quote.as_deref()) {
            write!(task, " (quote: \"{quote}\")")?;
        }

        writeln!(task)?;
    }

    Ok(task)
}

#[derive(Clone, Copy)]
enum ToolKind {
    Fold,
    Keep,
    Prune,
    Unchanged,
}

struct CompactTool {
    batch: Arc<Batch>,
    today: NaiveDate,
    kind: ToolKind,
}

pub(crate) fn compact_tools(batch: Arc<Batch>, today: NaiveDate) -> Vec<Arc<dyn Tool>> {
    [
        ToolKind::Fold,
        ToolKind::Keep,
        ToolKind::Prune,
        ToolKind::Unchanged,
    ]
    .into_iter()
    .map(|kind| {
        Arc::new(CompactTool {
            batch: batch.clone(),
            today,
            kind,
        }) as Arc<dyn Tool>
    })
    .collect()
}

#[async_trait]
impl Tool for CompactTool {
    fn name(&self) -> &str {
        match self.kind {
            ToolKind::Fold => "fold_memories",
            ToolKind::Keep => "keep_memory",
            ToolKind::Prune => "prune_memories",
            ToolKind::Unchanged => "keep_unchanged",
        }
    }

    fn description(&self) -> &str {
        match self.kind {
            ToolKind::Fold => {
                "Consolidate keep_id and drop_ids into one concise self-contained memory card (or one summary for action logs). Keeps every still-true detail, merges references, files category, and moves drop_ids to history."
            }
            ToolKind::Keep => {
                "Keep one memory while filing its category and optionally tightening its wording, dates, kind, core profile flag, or entity relation."
            }
            ToolKind::Prune => {
                "Retire low-value, duplicate, expired, or unused non-user memories to history with a short reason. Never prunes memories stated by the user."
            }
            ToolKind::Unchanged => {
                "Mark already-filed memories that need no text, category, profile, or relation edits as reviewed."
            }
        }
    }

    fn parameters(&self) -> Value {
        let id_prop = json!({"type": "string", "minLength": 1, "maxLength": MAX_ID});
        match self.kind {
            ToolKind::Fold => json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["keep_id", "drop_ids", "content", "category"],
                "properties": {
                    "keep_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID, "description": "Primary memory id to update and keep."},
                    "drop_ids": {"type": "array", "minItems": 1, "maxItems": MAX_BATCH_IDS, "items": id_prop, "description": "Other memory ids from this cluster absorbed into keep_id."},
                    "content": {"type": "string", "minLength": 1, "maxLength": MAX_CARD_CHARS, "description": "Concise third-person memory card (1 to 3 short sentences) preserving every lasting detail."},
                    "category": {"type": "string", "enum": MEMORY_CATEGORIES},
                    "kind": {"type": "string", "enum": COMPACT_KINDS},
                    "core": {"type": "boolean", "description": "True only for top lasting user-scope profile facts (identity, close people, core preferences, main work)."},
                    "valid_from": {"type": "string", "minLength": 10, "maxLength": 10, "description": "YYYY-MM-DD start date for temporary stays or plans."},
                    "valid_until": {"type": "string", "minLength": 10, "maxLength": 10, "description": "YYYY-MM-DD end date for temporary stays or plans."},
                    "clear_dates": {"type": "boolean", "description": "True when turning an ended dated memory into a lasting past-tense fact."},
                    "predicate": {"type": "string", "minLength": 1, "maxLength": MAX_TOPIC, "description": "Short topic or relation verb, such as works at or lives in."},
                    "subject": entity_schema(),
                    "object": entity_schema()
                }
            }),
            ToolKind::Keep => json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["id", "category"],
                "properties": {
                    "id": {"type": "string", "minLength": 1, "maxLength": MAX_ID},
                    "content": {"type": "string", "minLength": 1, "maxLength": MAX_CARD_CHARS, "description": "Optional revised sentence when clarifying wording or turning an ended event into past tense."},
                    "category": {"type": "string", "enum": MEMORY_CATEGORIES},
                    "kind": {"type": "string", "enum": COMPACT_KINDS},
                    "core": {"type": "boolean"},
                    "valid_from": {"type": "string", "minLength": 10, "maxLength": 10},
                    "valid_until": {"type": "string", "minLength": 10, "maxLength": 10},
                    "clear_dates": {"type": "boolean"},
                    "predicate": {"type": "string", "minLength": 1, "maxLength": MAX_TOPIC},
                    "subject": entity_schema(),
                    "object": entity_schema()
                }
            }),
            ToolKind::Prune => json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["ids", "reason"],
                "properties": {
                    "ids": {"type": "array", "minItems": 1, "maxItems": MAX_BATCH_IDS, "items": id_prop},
                    "reason": {"type": "string", "minLength": 1, "maxLength": MAX_REASON_CHARS, "description": "Short reason, such as one-off errand, expired appointment, or redundant step."}
                }
            }),
            ToolKind::Unchanged => json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["ids"],
                "properties": {
                    "ids": {"type": "array", "minItems": 1, "maxItems": MAX_BATCH_IDS, "items": id_prop}
                }
            }),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        match self.apply(ctx.args) {
            Ok(reply) => Ok(ToolResult::success(ctx.tool_call_id, reply)),
            Err(error) => Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FoldArgs {
    keep_id: String,
    drop_ids: Vec<String>,
    content: String,
    category: String,
    kind: Option<String>,
    core: Option<bool>,
    valid_from: Option<String>,
    valid_until: Option<String>,
    clear_dates: Option<bool>,
    predicate: Option<String>,
    subject: Option<Entity<i32>>,
    object: Option<Entity<i32>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepArgs {
    id: String,
    content: Option<String>,
    category: String,
    kind: Option<String>,
    core: Option<bool>,
    valid_from: Option<String>,
    valid_until: Option<String>,
    clear_dates: Option<bool>,
    predicate: Option<String>,
    subject: Option<Entity<i32>>,
    object: Option<Entity<i32>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PruneArgs {
    ids: Vec<String>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnchangedArgs {
    ids: Vec<String>,
}

fn check_no_nulls(args: &Value, schema: &Value) -> Result<()> {
    let fields = args
        .as_object()
        .ok_or_else(|| anyhow!("supply a JSON object of named arguments"))?;
    ensure!(
        fields
            .iter()
            .all(|(k, v)| !v.is_null() && schema["properties"].get(k).is_some()),
        "omit null or unexpected arguments"
    );
    Ok(())
}

fn parse_category(category: &str) -> Result<String> {
    let trimmed = category.trim();
    ensure!(
        MEMORY_CATEGORIES.contains(&trimmed),
        "category must be one of {}",
        MEMORY_CATEGORIES.join(", ")
    );
    Ok(trimmed.to_owned())
}

fn parse_kind(kind: Option<&str>, fallback: MemoryKind) -> Result<MemoryKind> {
    match kind {
        Some(raw) => raw
            .trim()
            .parse::<MemoryKind>()
            .map_err(|_| anyhow!("kind must be one of {}", COMPACT_KINDS.join(", "))),
        None => Ok(fallback),
    }
}

fn parse_strict_date(name: &str, raw: Option<&str>) -> Result<Option<NaiveDate>> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map(Some)
        .map_err(|_| anyhow!("{name} must be YYYY-MM-DD"))
}

fn resolve_observation(
    content: &str,
    kind: MemoryKind,
    predicate: Option<String>,
    subject: Option<Entity<i32>>,
    object: Option<Entity<i32>>,
    ids: &mut HashMap<i32, Identity>,
) -> Result<Option<Observation>> {
    if predicate.is_none() && subject.is_none() && object.is_none() {
        return Ok(None);
    }
    ensure!(
        !kind.is_episode(),
        "omit predicate, subject and object on action and event memories"
    );
    let predicate = predicate.context("predicate is required when subject or object is given")?;
    ensure!(
        redact(&predicate) == predicate,
        "omit secrets from predicate"
    );
    if object.is_some() {
        ensure!(
            subject.is_some(),
            "subject is required when object is given"
        );
    }
    let raw = Observation {
        subject,
        predicate,
        object,
    };
    raw.resolve(content, ids).map(Some)
}

fn merged_source(rows: &[&MemoryRow]) -> MemorySource {
    if let Some(private) = rows
        .iter()
        .copied()
        .find(|r| !matches!(r.source, MemorySource::User {} | MemorySource::Learned {}))
    {
        return private.source;
    }
    if rows.iter().any(|r| r.source == MemorySource::User {}) {
        return MemorySource::User {};
    }
    MemorySource::Learned {}
}

impl CompactTool {
    fn find_row(&self, id: &str) -> Result<MemoryRow> {
        self.batch
            .rows
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("memory {id} is not in this cluster"))
    }

    fn apply(&self, args: Value) -> Result<String> {
        check_no_nulls(&args, &self.parameters())?;

        match self.kind {
            ToolKind::Fold => self.apply_fold(args),
            ToolKind::Keep => self.apply_keep(args),
            ToolKind::Prune => self.apply_prune(args),
            ToolKind::Unchanged => self.apply_unchanged(args),
        }
    }

    fn apply_fold(&self, args: Value) -> Result<String> {
        let parsed: FoldArgs = serde_json::from_value(args)
            .context("check required fields and types for fold_memories")?;
        let keep_row = self.find_row(&parsed.keep_id)?;
        ensure!(
            (1..=MAX_BATCH_IDS).contains(&parsed.drop_ids.len()),
            "drop_ids must list 1 to {MAX_BATCH_IDS} memory ids"
        );
        let mut seen = HashSet::from([parsed.keep_id.as_str()]);
        let mut dropped = Vec::with_capacity(parsed.drop_ids.len());

        for drop_id in &parsed.drop_ids {
            ensure!(
                seen.insert(drop_id.as_str()),
                "duplicate memory id {drop_id} in fold_memories"
            );
            dropped.push(self.find_row(drop_id)?);
        }

        let content = redact(parsed.content.trim());
        ensure!(
            !content.is_empty() && content.chars().count() <= MAX_CARD_CHARS,
            "content must be 1 to {MAX_CARD_CHARS} characters"
        );
        let category = parse_category(&parsed.category)?;
        let all_rows: Vec<&MemoryRow> = std::iter::once(&keep_row).chain(dropped.iter()).collect();
        let all_logs = all_rows
            .iter()
            .all(|r| matches!(r.kind, MemoryKind::Action | MemoryKind::Summary));
        let default_kind = if all_logs {
            MemoryKind::Summary
        } else {
            keep_row.kind
        };
        let kind = parse_kind(parsed.kind.as_deref(), default_kind)?;

        let from = parse_strict_date("valid_from", parsed.valid_from.as_deref())?;
        let until = parse_strict_date("valid_until", parsed.valid_until.as_deref())?;
        let asked = validity(
            from.map(|d| d.to_string()).as_deref(),
            until.map(|d| d.to_string()).as_deref(),
        );
        let valid = if parsed.clear_dates == Some(true) {
            Validity::default()
        } else if let Some(explicit) = asked {
            explicit
        } else {
            merged_days(&all_rows, None, self.today).ok_or_else(|| {
                anyhow!(
                    "these memories mix an active dated stay/plan with a lasting fact; keep the active dated memory separate or supply valid_from/valid_until"
                )
            })?
        };
        let kind = kind.on(&valid);
        let any_core = all_rows.iter().any(|r| r.core);
        let core = parsed.core.unwrap_or(any_core)
            && keep_row.scope == Scope::User
            && !kind.is_record()
            && valid.until.is_none();
        let source = merged_source(&all_rows);

        let mut state = lock(&self.batch.state);
        for row in &all_rows {
            if state.claimed.contains(&row.id) {
                bail!("memory {} was already handled in this cluster", row.id);
            }
        }
        let mut ids = state.ids.clone();
        let observation = resolve_observation(
            &content,
            kind,
            parsed.predicate,
            parsed.subject,
            parsed.object,
            &mut ids,
        )?;
        state.ids = ids;
        for row in &all_rows {
            state.claimed.insert(row.id.clone());
        }
        let folded_count = dropped.len() + 1;
        let memory_id = keep_row.id.clone();
        state.compactions.push(CompactOp::Save {
            row: Box::new(keep_row),
            kept: Box::new(KeptMemory {
                content,
                category,
                source,
                kind,
                valid,
                core,
                observation,
            }),
            dropped,
        });
        let covered = state.claimed.len();
        state.prepared = Some(ImprovementEvent {
            at: Utc::now().to_rfc3339(),
            message: format!(
                "Folded {folded_count} memories ({covered} of {} covered)",
                self.batch.rows.len()
            ),
            memory_id: Some(memory_id),
        });
        Ok(format!(
            "Folded {folded_count} memories. ({covered}/{} covered)",
            self.batch.rows.len()
        ))
    }

    fn apply_keep(&self, args: Value) -> Result<String> {
        let parsed: KeepArgs = serde_json::from_value(args)
            .context("check required fields and types for keep_memory")?;
        let row = self.find_row(&parsed.id)?;
        let content = match parsed.content {
            Some(raw) => {
                let text = redact(raw.trim());
                ensure!(
                    !text.is_empty() && text.chars().count() <= MAX_CARD_CHARS,
                    "content must be 1 to {MAX_CARD_CHARS} characters"
                );
                text
            }
            None => row.content.clone(),
        };
        let category = parse_category(&parsed.category)?;
        let from = parse_strict_date("valid_from", parsed.valid_from.as_deref())?;
        let until = parse_strict_date("valid_until", parsed.valid_until.as_deref())?;
        let valid = if parsed.clear_dates == Some(true) {
            Validity::default()
        } else if from.is_some() || until.is_some() {
            Validity { from, until }
        } else if row.valid.ended(self.today) && content != row.content {
            Validity::default()
        } else {
            row.valid
        };
        let kind = parse_kind(parsed.kind.as_deref(), row.kind)?.on(&valid);
        let core = parsed.core.unwrap_or(row.core)
            && row.scope == Scope::User
            && !kind.is_record()
            && valid.until.is_none();

        let mut state = lock(&self.batch.state);
        if state.claimed.contains(&row.id) {
            bail!("memory {} was already handled in this cluster", row.id);
        }
        let mut ids = state.ids.clone();
        let observation = resolve_observation(
            &content,
            kind,
            parsed.predicate,
            parsed.subject,
            parsed.object,
            &mut ids,
        )?;
        state.ids = ids;
        let memory_id = row.id.clone();
        let source = row.source;
        state.claimed.insert(memory_id.clone());
        state.compactions.push(CompactOp::Save {
            row: Box::new(row),
            kept: Box::new(KeptMemory {
                content,
                category,
                source,
                kind,
                valid,
                core,
                observation,
            }),
            dropped: Vec::new(),
        });
        let covered = state.claimed.len();
        state.prepared = Some(ImprovementEvent {
            at: Utc::now().to_rfc3339(),
            message: format!(
                "Prepared {covered} of {} in this cluster",
                self.batch.rows.len()
            ),
            memory_id: Some(memory_id),
        });
        Ok(format!(
            "Kept memory. ({covered}/{} covered)",
            self.batch.rows.len()
        ))
    }

    fn apply_prune(&self, args: Value) -> Result<String> {
        let parsed: PruneArgs = serde_json::from_value(args)
            .context("check required fields and types for prune_memories")?;
        ensure!(
            (1..=MAX_BATCH_IDS).contains(&parsed.ids.len()),
            "ids must list 1 to {MAX_BATCH_IDS} memory ids"
        );
        let reason = redact(parsed.reason.trim());
        ensure!(
            !reason.is_empty() && reason.chars().count() <= MAX_REASON_CHARS,
            "reason must be 1 to {MAX_REASON_CHARS} characters"
        );
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(parsed.ids.len());

        for id in &parsed.ids {
            ensure!(
                seen.insert(id.as_str()),
                "duplicate memory id {id} in prune_memories"
            );
            let row = self.find_row(id)?;
            if matches!(row.source, MemorySource::User {}) {
                bail!(
                    "memory {} was stated by the user and cannot be pruned; keep it with keep_memory or fold it with fold_memories",
                    row.id
                );
            }
            rows.push(row);
        }

        let mut state = lock(&self.batch.state);
        for row in &rows {
            if state.claimed.contains(&row.id) {
                bail!("memory {} was already handled in this cluster", row.id);
            }
        }
        let first_id = rows.first().map(|r| r.id.clone());
        let count = rows.len();
        for row in rows {
            state.claimed.insert(row.id.clone());
            state.compactions.push(CompactOp::Prune {
                row: Box::new(row),
                reason: reason.clone(),
            });
        }
        let covered = state.claimed.len();
        state.prepared = Some(ImprovementEvent {
            at: Utc::now().to_rfc3339(),
            message: format!(
                "Pruned {count} memories ({covered} of {} covered)",
                self.batch.rows.len()
            ),
            memory_id: first_id,
        });
        Ok(format!(
            "Pruned {count} memories. ({covered}/{} covered)",
            self.batch.rows.len()
        ))
    }

    fn apply_unchanged(&self, args: Value) -> Result<String> {
        let parsed: UnchangedArgs = serde_json::from_value(args)
            .context("check required fields and types for keep_unchanged")?;
        ensure!(
            (1..=MAX_BATCH_IDS).contains(&parsed.ids.len()),
            "ids must list 1 to {MAX_BATCH_IDS} memory ids"
        );
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(parsed.ids.len());

        for id in &parsed.ids {
            ensure!(
                seen.insert(id.as_str()),
                "duplicate memory id {id} in keep_unchanged"
            );
            let row = self.find_row(id)?;
            if row.category == UNFILED || !MEMORY_CATEGORIES.contains(&row.category.as_str()) {
                bail!(
                    "memory {} is unfiled; call keep_memory or fold_memories to assign its category",
                    row.id
                );
            }
            rows.push(row);
        }

        let mut state = lock(&self.batch.state);
        for row in &rows {
            if state.claimed.contains(&row.id) {
                bail!("memory {} was already handled in this cluster", row.id);
            }
        }
        let first_id = rows.first().map(|r| r.id.clone());
        let count = rows.len();
        for row in rows {
            state.claimed.insert(row.id.clone());
            state
                .compactions
                .push(CompactOp::Unchanged { row: Box::new(row) });
        }
        let covered = state.claimed.len();
        state.prepared = Some(ImprovementEvent {
            at: Utc::now().to_rfc3339(),
            message: format!(
                "Prepared {covered} of {} in this cluster",
                self.batch.rows.len()
            ),
            memory_id: first_id,
        });
        Ok(format!(
            "Marked {count} unchanged. ({covered}/{} covered)",
            self.batch.rows.len()
        ))
    }
}
