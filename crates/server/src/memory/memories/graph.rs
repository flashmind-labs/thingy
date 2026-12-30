//! A fact owns its entity mentions. Removing it also removes the names and links it supplied.

use crate::{
    lock,
    protocol::{
        ImprovementEvent, MemoryEndpoint, MemoryEntity, MemoryImprovement, MemoryLink,
        MemoryRelation,
    },
    store::MemoryRow,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use std::{collections::HashMap, fmt::Write, sync::Mutex};
use uuid::Uuid;

mod compact;
mod evidence;
mod tools;
pub(crate) use compact::{ClusterItem, CompactOp, compact_tools};
pub(crate) use evidence::lookups;
pub(crate) use tools::{batch_tools, keeper_tools, relation_tools};

const MAX_ENTITY: usize = 160;
const MAX_ALIASES: usize = 3;
pub(crate) const MAX_TOPIC: usize = 120;
const MAX_NEW: i32 = 32;
const MAX_KNOWN: i32 = 80;

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, strum::Display, strum::EnumString,
)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Person,
    Organization,
    Project,
    Place,
    Pet,
    Thing,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entity<I> {
    pub(super) id: I,
    pub(super) kind: Kind,
    pub(super) name: String,
    #[serde(default)]
    pub(super) aliases: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Observation<I = Uuid> {
    pub(super) subject: Option<Entity<I>>,
    pub(super) predicate: String,
    pub(super) object: Option<Entity<I>>,
}

impl<I: PartialEq> PartialEq for Entity<I> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.kind == other.kind
            && self.name == other.name
            && self.aliases == other.aliases
    }
}

impl<I: Eq> Eq for Entity<I> {}

impl From<Entity<Uuid>> for MemoryEntity {
    fn from(entity: Entity<Uuid>) -> Self {
        Self {
            id: entity.id,
            name: entity.name,
            kind: entity.kind.to_string(),
            aliases: entity.aliases,
        }
    }
}

impl TryFrom<MemoryEndpoint> for Entity<Uuid> {
    type Error = anyhow::Error;

    fn try_from(endpoint: MemoryEndpoint) -> Result<Self> {
        let name = endpoint.name.trim();
        ensure!(
            !name.is_empty()
                && name.chars().count() <= MAX_ENTITY
                && !name.contains(char::is_control),
            "Use a name of up to 160 characters."
        );
        Ok(Self {
            id: endpoint.id.unwrap_or_else(Uuid::new_v4),
            name: name.to_owned(),
            kind: endpoint.kind.parse()?,
            aliases: Vec::new(),
        })
    }
}

impl TryFrom<MemoryRelation> for Observation {
    type Error = anyhow::Error;

    fn try_from(relation: MemoryRelation) -> Result<Self> {
        let predicate = relation.predicate.trim();
        ensure!(
            !predicate.is_empty()
                && predicate.chars().count() <= MAX_TOPIC
                && !predicate.contains(char::is_control),
            "Use a label of up to 120 characters."
        );
        let observation = Self {
            subject: relation.subject.map(Entity::try_from).transpose()?,
            predicate: predicate.to_owned(),
            object: relation.object.map(Entity::try_from).transpose()?,
        };
        if let (Some(a), Some(b)) = (&observation.subject, &observation.object) {
            ensure!(a.id != b.id, "Choose two different entities.");
        }
        Ok(observation)
    }
}

impl Observation {
    pub(crate) fn link(self, id: String, scope: String) -> MemoryLink {
        MemoryLink {
            id,
            scope,
            subject: self.subject.map(MemoryEntity::from),
            object: self.object.map(MemoryEntity::from),
            predicate: self.predicate,
        }
    }

    pub(crate) fn keep_aliases(&mut self, previous: &MemoryLink) {
        for entity in self.subject.iter_mut().chain(&mut self.object) {
            if let Some(old) = previous
                .subject
                .iter()
                .chain(&previous.object)
                .find(|e| e.id == entity.id && e.name == entity.name)
            {
                entity.aliases.clone_from(&old.aliases);
            }
        }
    }

    pub(crate) fn kind_of(&self, id: Uuid) -> Option<Kind> {
        self.entities().find(|e| e.id == id).map(|e| e.kind)
    }

    /// Keep each spelling on the fact that supplied it.
    pub(crate) fn merge_into(&mut self, source: Uuid, target: Uuid) {
        for entity in self.subject.iter_mut().chain(&mut self.object) {
            if entity.id == source {
                entity.id = target;
            }
        }
    }

    pub(crate) fn relabel(&mut self, predicate: &str) {
        self.predicate = predicate.to_owned();
    }

    pub(super) fn entities(&self) -> impl Iterator<Item = &Entity<Uuid>> {
        self.subject.iter().chain(&self.object)
    }

    pub(crate) fn entity_refs(&self) -> Vec<(Uuid, String, String)> {
        self.entities()
            .map(|entity| (entity.id, entity.kind.to_string(), entity.name.clone()))
            .collect()
    }

    pub(crate) fn ids(&self) -> Vec<Uuid> {
        self.entities().map(|entity| entity.id).collect()
    }

    /// Reuse the fact's own vector when the topic is already explicit.
    pub(crate) fn search_text(&self, row: &MemoryRow) -> Option<String> {
        let content = row.content.to_lowercase();
        if content.contains(&self.predicate.to_lowercase())
            && self
                .entities()
                .all(|e| content.contains(&e.name.to_lowercase()))
        {
            return None;
        }

        let mut parts = Vec::new();

        if let Some(subject) = &self.subject {
            parts.push(subject.name.as_str());
        }

        parts.push(&self.predicate);

        if let Some(object) = &self.object {
            parts.push(&object.name);
        }

        Some(format!("{}\n{}", parts.join(" "), row.content))
    }
}

#[derive(Clone)]
pub(super) struct Identity {
    pub(super) id: Uuid,
    pub(super) kind: Kind,
    pub(super) names: Vec<String>,
}

impl<I> Entity<I> {
    pub(super) fn names(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .map(|name| name.to_lowercase())
    }
}

impl Entity<i32> {
    fn resolve(self, content: &str, ids: &mut HashMap<i32, Identity>) -> Result<Entity<Uuid>> {
        let grounded = |name: &str| {
            !name.trim().is_empty() && name.chars().count() <= MAX_ENTITY && content.contains(name)
        };
        ensure!(grounded(&self.name), "unrecognized entity name");
        ensure!(
            self.aliases.len() <= MAX_ALIASES && self.aliases.iter().all(|n| grounded(n)),
            "use up to three aliases quoted from this memory"
        );
        ensure!(
            (-MAX_NEW..=MAX_KNOWN).contains(&self.id) && self.id != 0,
            "use a listed positive reference or a new one from -32 to -1"
        );

        let identity = if self.id < 0 {
            ids.entry(self.id).or_insert_with(|| Identity {
                id: Uuid::new_v4(),
                kind: self.kind,
                names: self.names().collect(),
            })
        } else {
            ids.get(&self.id)
                .ok_or_else(|| anyhow::anyhow!("unknown entity reference"))?
        };
        ensure!(
            identity.kind == self.kind && self.names().any(|name| identity.names.contains(&name)),
            "inconsistent entity reference"
        );

        Ok(Entity {
            id: identity.id,
            kind: self.kind,
            name: self.name,
            aliases: self.aliases,
        })
    }
}

impl Observation<i32> {
    pub(super) fn resolve(
        self,
        content: &str,
        ids: &mut HashMap<i32, Identity>,
    ) -> Result<Observation> {
        let predicate = self.predicate.trim();
        ensure!(
            !predicate.is_empty()
                && predicate.chars().count() <= MAX_TOPIC
                && !predicate.contains(char::is_control),
            "invalid observation topic"
        );
        let mut resolve = |entity: Entity<i32>| entity.resolve(content, ids);

        Ok(Observation {
            subject: self.subject.map(&mut resolve).transpose()?,
            predicate: predicate.to_owned(),
            object: self.object.map(&mut resolve).transpose()?,
        })
    }
}

/// Entity references are local to one batch or one inspected memory.
#[derive(Default)]
struct State {
    ids: HashMap<i32, Identity>,
    edits: HashMap<String, Option<Observation>>,
    compactions: Vec<CompactOp>,
    claimed: std::collections::HashSet<String>,
    activity: Vec<ImprovementEvent>,
    lookups: usize,
    prepared: Option<ImprovementEvent>,
    source_reads: u32,
    source_unavailable: bool,
}

pub(crate) struct Batch {
    rows: Vec<MemoryRow>,
    state: Mutex<State>,
    pub(crate) task: String,
}

impl Batch {
    pub(crate) fn new(rows: Vec<MemoryRow>, known: Vec<Observation>) -> Result<Self> {
        let mut state = State::default();
        let mut task = String::from("Existing entity references (positive):\n");

        for observation in known {
            for entity in observation.entities() {
                let id = i32::try_from(state.ids.len() + 1)?;
                state.ids.insert(
                    id,
                    Identity {
                        id: entity.id,
                        kind: entity.kind,
                        names: entity.names().collect(),
                    },
                );
                writeln!(
                    task,
                    "{id}. {:?} {} (aliases: {}) - {}",
                    entity.kind,
                    entity.name,
                    entity.aliases.join(", "),
                    observation.predicate
                )?;
            }
        }

        writeln!(task, "Memories to annotate:")?;

        for row in &rows {
            writeln!(task, "{}: {}", row.id, row.content)?;
        }

        Ok(Self {
            rows,
            state: Mutex::new(state),
            task,
        })
    }

    fn edit(&self, id: &str, item: Option<Observation<i32>>) -> Result<()> {
        let row = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("use a memory id from this batch"))?;
        let mut state = lock(&self.state);
        // Reject the whole call if either endpoint is invalid.
        let mut ids = state.ids.clone();
        let resolved = item
            .map(|o| o.resolve(&row.content, &mut ids))
            .transpose()?;
        state.ids = ids;
        state.edits.insert(id.to_owned(), resolved);
        let count = state.edits.len();
        state.prepared = Some(ImprovementEvent {
            at: chrono::Utc::now().to_rfc3339(),
            message: format!("Prepared {count} of {} in this batch", self.rows.len()),
            memory_id: Some(id.to_owned()),
        });
        Ok(())
    }

    pub(crate) fn add_activity(&self, report: &mut MemoryImprovement) {
        let state = lock(&self.state);
        report.activity.extend_from_slice(&state.activity);
        report.source_reads += state.source_reads;
        report.source_unavailable |= state.source_unavailable;
    }

    pub(crate) fn note(&self, message: impl Into<String>) {
        let mut state = lock(&self.state);
        if state.activity.len() < 32 {
            state.activity.push(ImprovementEvent {
                at: chrono::Utc::now().to_rfc3339(),
                message: message.into(),
                memory_id: None,
            });
        }
    }

    pub(crate) fn prepared(&self) -> Option<ImprovementEvent> {
        lock(&self.state).prepared.clone()
    }

    pub(crate) fn take_edits(&self) -> Vec<(MemoryRow, Option<Observation>)> {
        let mut state = lock(&self.state);
        self.rows
            .iter()
            .filter_map(|row| state.edits.remove(&row.id).map(|item| (row.clone(), item)))
            .collect()
    }

    pub(crate) fn for_compaction(
        items: Vec<ClusterItem>,
        known: Vec<Observation>,
        today: chrono::NaiveDate,
        zone: chrono_tz::Tz,
    ) -> Result<Self> {
        let mut state = State::default();
        let task = compact::format_cluster_task(&items, &known, today, zone, &mut state.ids)?;
        let rows = items.into_iter().map(|item| item.row).collect();
        Ok(Self {
            rows,
            state: Mutex::new(state),
            task,
        })
    }

    pub(crate) fn take_compactions(&self) -> Vec<CompactOp> {
        std::mem::take(&mut lock(&self.state).compactions)
    }
}
