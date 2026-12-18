//! Memories, as the Memories view lists them, with what each is about.

use crate::{error::Result, thingy::Thingy};
use serde::Serialize;
use thingy_proto::{ListMemories, ListMemoryScopes, Memory, MemoryScope};

/// A memory as the windows show it.
#[derive(Serialize)]
pub struct MemoryView {
    pub id: String,
    pub content: String,
    pub category: String,
    /// `user`, `learned`, `email` or `slack`.
    pub source: &'static str,
    pub updated: String,
    pub valid_from: Option<String>,
    pub valid_until: Option<String>,
    pub quote: Option<String>,
    /// RFC 3339 of when it happened or was said; `None` from servers before it.
    pub at: Option<String>,
    /// fact, preference, person, plan, event, action or decision.
    pub kind: Option<String>,
    /// The chat it was learned in, while the chat is kept.
    pub chat: Option<String>,
    /// Learned in a chat since deleted.
    pub chat_deleted: bool,
}

impl From<Memory> for MemoryView {
    fn from(m: Memory) -> Self {
        Self {
            id: m.id,
            content: m.content,
            category: m.category,
            source: Into::<&'static str>::into(m.source),
            updated: m.updated,
            valid_from: m.valid_from,
            valid_until: m.valid_until,
            quote: m.quote,
            at: m.at,
            kind: m.kind,
            chat: m.chat.map(|chat| chat.to_string()),
            chat_deleted: m.chat_deleted,
        }
    }
}

/// What a memory is about when it is not the user.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ScopeView {
    /// A machine by its key, with its name while the machine is known.
    Machine {
        id: String,
        name: Option<String>,
    },
    Project {
        name: String,
    },
    /// One of the user's accounts, by app, such as `github`.
    Account {
        app: String,
    },
}

impl From<MemoryScope> for ScopeView {
    fn from(scope: MemoryScope) -> Self {
        match scope {
            MemoryScope::Machine { id, name } => Self::Machine { id, name },
            MemoryScope::Project { name } => Self::Project { name },
            MemoryScope::Account { app } => Self::Account { app },
        }
    }
}

/// A memory's subject, by `Memory::id`.
#[derive(Serialize)]
pub struct MemoryScopeView {
    pub id: String,
    pub scope: ScopeView,
}

impl Thingy {
    pub async fn list_memories(&self) -> Result<Vec<MemoryView>> {
        let memories = self.call(ListMemories {}).await?;
        Ok(memories.into_iter().map(MemoryView::from).collect())
    }

    /// What each memory that is not about the user is about. A memory
    /// missing here is about the user.
    pub async fn list_memory_scopes(&self) -> Result<Vec<MemoryScopeView>> {
        let scoped = self.call(ListMemoryScopes {}).await?;
        Ok(scoped
            .into_iter()
            .map(|memory| MemoryScopeView {
                id: memory.id,
                scope: memory.scope.into(),
            })
            .collect())
    }
}
