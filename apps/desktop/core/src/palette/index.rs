//! The palette's index: what each thing is called on screen and the
//! lowercase texts it is found by, group by group. `palette-rank.ts` ranks
//! it. Entry points: `build_index` and `find_text`.

use super::lists::PaletteLists;
use crate::{error::section, thingy::Thingy};
use serde::Serialize;
use std::{cmp::Reverse, sync::Arc};
use strum::IntoEnumIterator;
use thingy_proto::{Session, SessionMatch};

/// Chat text is searched from this many characters.
const MIN_TEXT_QUERY: usize = 2;

/// A view the palette can go to without a search.
#[derive(Clone, Copy, strum::EnumIter, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum PaletteAction {
    NewChat,
    AllChats,
    Profile,
    Memories,
    Routines,
    Skills,
    Apps,
    Settings,
}

impl PaletteAction {
    /// Whether it opens something only a subscription has.
    fn needs_subscription(self) -> bool {
        matches!(
            self,
            Self::NewChat
                | Self::AllChats
                | Self::Profile
                | Self::Memories
                | Self::Routines
                | Self::Skills
                | Self::Apps
        )
    }

    fn title(self) -> &'static str {
        match self {
            Self::NewChat => "New chat",
            Self::AllChats => "All chats",
            Self::Profile => "Profile",
            Self::Memories => "Memories",
            Self::Routines => "Routines",
            Self::Skills => "Skills",
            Self::Apps => "Apps",
            Self::Settings => "Settings",
        }
    }
}

/// The groups of hits, in the order the palette lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    Action,
    Setting,
    Chat,
    Memory,
    Routine,
}

/// A section of the Settings sheet, by the id the sheet's nav goes to.
#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum SettingsSection {
    Devices,
    Apps,
    General,
}

impl SettingsSection {
    /// Whether the page is only there with a subscription.
    fn needs_subscription(self) -> bool {
        matches!(self, Self::Devices | Self::Apps)
    }

    fn title(self) -> &'static str {
        match self {
            Self::Devices => "Account",
            Self::Apps => "Apps",
            Self::General => "General",
        }
    }
}

/// Every setting the palette finds, with the section of the sheet that
/// holds it.
fn settings() -> impl Iterator<Item = (String, SettingsSection)> {
    use SettingsSection::*;
    let fixed = [
        ("Account", Devices),
        ("Devices", Devices),
        ("Unlink this Mac", Devices),
        ("Apps", Apps),
        ("Launch at login", General),
        ("Voice notes", General),
        ("When I stop talking", General),
    ];
    fixed
        .into_iter()
        .map(|(title, section)| (title.to_owned(), section))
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

/// Everything the palette finds, a list per group, each in the order its
/// ties list.
#[derive(Debug, Serialize)]
pub struct Index {
    actions: Vec<Entry>,
    settings: Vec<Entry>,
    /// Newest first.
    chats: Vec<Entry>,
    memories: Vec<Entry>,
    routines: Vec<Entry>,
}

fn action_entry(action: PaletteAction) -> Entry {
    let (id, title) = (<&'static str>::from(action), action.title());
    Entry::new(
        HitKind::Action,
        id.into(),
        title.into(),
        String::new(),
        &[title],
    )
}

fn setting_entry(title: String, section: SettingsSection) -> Entry {
    let id = <&'static str>::from(section).to_owned();
    let detail = format!("Settings · {}", section.title());
    let keys = [title.as_str()];
    Entry::new(HitKind::Setting, id, title.clone(), detail, &keys)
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
        actions: PaletteAction::iter()
            .filter(|action| !(local && action.needs_subscription()))
            .map(action_entry)
            .collect(),
        settings: settings()
            .filter(|(_, section)| !(local && section.needs_subscription()))
            .map(|(t, s)| setting_entry(t, s))
            .collect(),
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

#[cfg(test)]
#[path = "../tests/palette_index.rs"]
mod tests;
