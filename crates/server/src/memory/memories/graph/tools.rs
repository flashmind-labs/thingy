//! Shared annotation tools. The offline agent never gets access to the user's other memories.
use super::{Batch, Entity, MAX_ALIASES, MAX_ENTITY, MAX_KNOWN, MAX_NEW, MAX_TOPIC, Observation};
use crate::protocol::{AgentAction, AgentName};
use crate::{account::user::User, lock, memory::memories::did::redact, store::Fact};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

const MAX_ID: usize = 100;
const MAX_DETAIL: usize = 1000;
const MAX_OPEN: usize = 32;

enum Access {
    Batch(Arc<Batch>),
    Keeper {
        user: Arc<User>,
        /// The chat the keeper is reading, for the agent log.
        chat: Option<Uuid>,
        inspected: Mutex<HashMap<String, Batch>>,
    },
}

#[derive(Clone, Copy)]
enum Operation {
    Inspect,
    Refine,
    Observe,
    Relate,
    Skip,
}

struct MemoryTool {
    access: Arc<Access>,
    op: Operation,
}

pub(crate) fn keeper_tools(user: &Arc<User>, chat: Option<Uuid>) -> Vec<Arc<dyn Tool>> {
    tools(
        Access::Keeper {
            user: user.clone(),
            chat,
            inspected: Mutex::default(),
        },
        &[
            Operation::Inspect,
            Operation::Refine,
            Operation::Observe,
            Operation::Relate,
        ],
    )
}

pub(crate) fn relation_tools(user: &Arc<User>) -> Vec<Arc<dyn Tool>> {
    tools(
        Access::Keeper {
            user: user.clone(),
            chat: None,
            inspected: Mutex::default(),
        },
        &[Operation::Inspect, Operation::Observe, Operation::Relate],
    )
}

pub(crate) fn batch_tools(batch: Arc<Batch>) -> Vec<Arc<dyn Tool>> {
    tools(
        Access::Batch(batch),
        &[Operation::Observe, Operation::Relate, Operation::Skip],
    )
}

fn tools(access: Access, ops: &[Operation]) -> Vec<Arc<dyn Tool>> {
    let access = Arc::new(access);
    ops.iter()
        .map(|&op| {
            Arc::new(MemoryTool {
                access: access.clone(),
                op,
            }) as Arc<dyn Tool>
        })
        .collect()
}

pub(super) fn entity_schema() -> Value {
    let name = json!({"type":"string","minLength":1,"maxLength":MAX_ENTITY});
    json!({
        "type":"object","additionalProperties":false,
        "properties":{
            "id":{"type":"integer","minimum":-MAX_NEW,"maximum":MAX_KNOWN,
                "description":"Use a listed positive reference for the same entity. Give each new entity a distinct negative number and reuse it in this batch. Never use zero."},
            "kind":{"type":"string","enum":["person","organization","project","place","pet","thing"]},
            "name":name,
            "aliases":{"type":"array","maxItems":MAX_ALIASES,"items":name}
        },
        "required":["id","kind","name"],
        "description":"Quote names and aliases exactly from the memory. Keep namesakes separate."
    })
}

#[async_trait]
impl Tool for MemoryTool {
    fn name(&self) -> &str {
        match self.op {
            Operation::Inspect => "inspect_memory",
            Operation::Refine => "refine_memory",
            Operation::Observe => "set_observation",
            Operation::Relate => "set_relation",
            Operation::Skip => "skip_memory",
        }
    }

    fn description(&self) -> &str {
        match self.op {
            Operation::Inspect => {
                "Read a fact and its local entity references before editing. Inspect again after each edit."
            }
            Operation::Refine => {
                "Add confirmed details to the same fact. Supply the complete revised sentence. Keeps history, dates and kind. Inspect it again to set its topic or relation."
            }
            Operation::Observe => {
                "Set or replace one fact's topic and optional named subject. Omit the subject for the user. Replaces any previous relation."
            }
            Operation::Relate => {
                "Set or replace the main relationship stated in one fact, from a named subject to a named object. Use a short predicate such as works at."
            }
            Operation::Skip => {
                "Mark a fact as reviewed when no useful topic or relationship applies."
            }
        }
    }

    fn parameters(&self) -> Value {
        let mut properties = json!({"id":{"type":"string","minLength":1,"maxLength":MAX_ID,"description":"Memory id."}});
        let mut required = vec!["id"];

        match self.op {
            Operation::Inspect | Operation::Skip => {}
            Operation::Refine => {
                properties["text"] = json!({"type":"string","minLength":1,"maxLength":MAX_DETAIL});
                required.push("text");
            }
            Operation::Observe | Operation::Relate => {
                properties["predicate"] =
                    json!({"type":"string","minLength":1,"maxLength":MAX_TOPIC});
                properties["subject"] = entity_schema();
                required.push("predicate");

                if matches!(self.op, Operation::Relate) {
                    properties["object"] = entity_schema();
                    required.extend(["subject", "object"]);
                }
            }
        }

        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> Result<ToolResult> {
        match self.apply(ctx.args).await {
            Ok(text) => Ok(ToolResult::success(ctx.tool_call_id, text)),
            Err(error) => Ok(ToolResult::failure(ctx.tool_call_id, error.to_string())),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    id: String,
    text: Option<String>,
    subject: Option<Entity<i32>>,
    predicate: Option<String>,
    object: Option<Entity<i32>>,
}

impl MemoryTool {
    async fn apply(&self, args: Value) -> Result<String> {
        let schema = self.parameters();
        ensure!(
            args.as_object().is_some_and(|fields| fields
                .iter()
                .all(|(key, value)| !value.is_null() && schema["properties"].get(key).is_some())),
            "omit null or unexpected arguments"
        );
        let Arguments {
            id,
            text,
            subject,
            predicate,
            object,
        } = serde_json::from_value(args)
            .context("check required fields, entity kinds and argument types")?;
        ensure!(
            !id.is_empty() && id.chars().count() <= MAX_ID,
            "invalid memory id"
        );

        let item = match self.op {
            Operation::Observe | Operation::Relate => {
                if matches!(self.op, Operation::Relate) {
                    ensure!(
                        subject.is_some() && object.is_some(),
                        "a relation requires both subject and object"
                    );
                }

                let predicate = predicate.context("predicate is required")?;
                ensure!(
                    redact(&predicate) == predicate,
                    "omit secrets from the topic"
                );
                Some(Observation {
                    subject,
                    predicate,
                    object,
                })
            }
            Operation::Skip => None,
            Operation::Inspect | Operation::Refine => {
                let Access::Keeper {
                    user,
                    chat,
                    inspected,
                } = self.access.as_ref()
                else {
                    anyhow::bail!("keeper only")
                };

                if matches!(self.op, Operation::Inspect) {
                    let batch = user.inspect_memory(&id).await?;
                    let output = batch.task.clone();
                    let mut open = lock(inspected);
                    ensure!(
                        open.len() < MAX_OPEN || open.contains_key(&id),
                        "finish an inspected memory first"
                    );
                    open.insert(id, batch);
                    return Ok(output);
                }

                let text = text.context("text is required")?;
                ensure!(
                    !text.trim().is_empty() && text.chars().count() <= MAX_DETAIL,
                    "give one sentence of up to 1000 characters"
                );
                let batch = lock(inspected)
                    .remove(&id)
                    .context("inspect this memory first")?;
                let row = batch.rows.first().context("missing memory")?;
                let current = user.memories_by_ids(std::slice::from_ref(&id)).await?;
                ensure!(
                    current
                        .first()
                        .is_some_and(|r| r.content == row.content && r.scope == row.scope),
                    "memory changed, inspect it again"
                );
                let revised = redact(&text);
                let fact = Fact {
                    content: &revised,
                    source: row.source,
                    category: Some(&row.category),
                    valid: None,
                    origin: None,
                    scope: None,
                    at: None,
                    kind: None,
                    refs: Vec::new(),
                };
                ensure!(
                    user.replace_memory_because(&id, fact, Some("Added detail"))
                        .await?
                        .is_some(),
                    "memory no longer exists"
                );
                user.note(
                    AgentName::MemoryKeeper,
                    AgentAction::MemoryUpdated,
                    *chat,
                    Some(&revised),
                )
                .await;
                return Ok("Updated. Inspect again before adding a topic or relation.".into());
            }
        };

        match self.access.as_ref() {
            Access::Batch(batch) => {
                batch.edit(&id, item)?;
                Ok("Recorded.".into())
            }
            Access::Keeper {
                user, inspected, ..
            } => {
                let batch = {
                    let mut open = lock(inspected);
                    open.get(&id)
                        .context("inspect this memory first")?
                        .edit(&id, item)?;
                    open.remove(&id).context("inspect this memory first")?
                };
                let entities = user.apply_observation(&batch).await?;

                if entities.is_empty() {
                    Ok("Recorded.".into())
                } else {
                    let list: Vec<String> = entities
                        .into_iter()
                        .map(|(eid, kind, name)| format!("{name} [kind={kind}, id={eid}]"))
                        .collect();
                    Ok(format!("Recorded. Entities: {}", list.join(", ")))
                }
            }
        }
    }
}
