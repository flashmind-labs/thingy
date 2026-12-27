//! The palette's index: what each thing is called on screen and the
//! lowercase texts it is found by, group by group. `palette-rank.ts` ranks
//! it. Entry points: `build_index` and `find_text`.

use crate::{error::section, thingy::Thingy};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, sync::Arc};
use thingy_proto::{Cron, Memory, Session, SessionMatch};

/// Chat text is searched from this many characters.
const MIN_TEXT_QUERY: usize = 2;

/// The lists the index is built from. A list stays `None` until it was read
/// once; after that the last answer stays when a read fails.
#[derive(Default, Serialize, Deserialize)]
pub struct PaletteLists {
    pub(super) memories: Option<Vec<Memory>>,
    pub(super) routines: Option<Vec<Cron>>,
    /// From the local copy of the chats, which has its own file.
    #[serde(skip)]
    pub(super) chats: Option<Vec<Session>>,
    /// Set while the app has no subscription: the index leaves out what is the assistant's.
    #[serde(skip)]
    pub(super) without_subscription: bool,
}

/// The groups of hits, in the order the palette lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    Chat,
    Memory,
    Routine,
}

/// One thing the palette can find.
#[derive(Debug, Serialize)]
pub struct Entry {
    pub kind: HitKind,
    pub id: String,
    pub title: String,
    pub detail: String,
    /// When a chat's turns last changed, in milliseconds since the Unix epoch.
    /// `None` for every other kind.
    pub updated_at: Option<i64>,
    /// An archived chat: found, and left out of the recent ones.
    pub archived: bool,
    /// The lowercase texts it is found by.
    pub keys: Vec<String>,
}

impl Entry {
    pub(super) fn new(
        kind: HitKind,
        id: String,
        title: String,
        detail: String,
        keys: &[&str],
    ) -> Self {
        Self {
            kind,
            id,
            title,
            detail,
            updated_at: None,
            archived: false,
            keys: keys.iter().map(|key| key.to_lowercase()).collect(),
        }
    }
}

/// The chats, memories and routines, a list per group, each in the order its
/// ties list. The window adds the rest (`palette-index.ts`).
#[derive(Debug, Serialize)]
pub struct Index {
    /// Newest first.
    chats: Vec<Entry>,
    memories: Vec<Entry>,
    routines: Vec<Entry>,
}

fn chat_entry(session: &Session) -> Entry {
    let (id, title) = (session.id.clone(), session.title.clone());
    Entry {
        updated_at: Some(session.updated_at),
        archived: session.archived,
        ..Entry::new(HitKind::Chat, id, title, String::new(), &[&session.title])
    }
}

/// A chat whose messages hold what was typed, with the snippet that does.
fn text_entry(found: SessionMatch) -> Entry {
    let SessionMatch {
        session, snippet, ..
    } = found;
    Entry {
        updated_at: Some(session.updated_at),
        archived: session.archived,
        ..Entry::new(HitKind::Chat, session.id, session.title, snippet, &[])
    }
}

/// The index of `lists`.
pub fn build_index(lists: &PaletteLists) -> Index {
    let mut chats: Vec<&Session> = lists.chats.iter().flatten().collect();
    chats.sort_by_key(|s| Reverse(s.updated_at));
    let memories = lists.memories.iter().flatten().map(|m| {
        let (id, content) = (m.id.clone(), m.content.clone());
        Entry::new(
            HitKind::Memory,
            id,
            content,
            m.category.clone(),
            &[&m.content],
        )
    });
    let routines = lists.routines.iter().flatten().map(|r| {
        let (id, label) = (r.id.clone(), r.label.clone());
        Entry::new(HitKind::Routine, id, label, r.schedule.clone(), &[&r.label])
    });
    let local = lists.without_subscription;
    Index {
        chats: chats
            .into_iter()
            .map(chat_entry)
            .filter(|_| !local)
            .collect(),
        memories: memories.filter(|_| !local).collect(),
        routines: routines.filter(|_| !local).collect(),
    }
}

/// The chats whose messages hold `query`. The window asks one at a time.
pub async fn find_text(thingy: &Arc<Thingy>, query: &str) -> Vec<Entry> {
    let query = query.trim().to_owned();

    if query.chars().count() < MIN_TEXT_QUERY {
        return Vec::new();
    }

    let found = section("chat text", thingy.search(query).await).unwrap_or_default();
    found.into_iter().map(text_entry).collect()
}
