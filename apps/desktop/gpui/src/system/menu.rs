//! What the tray menu holds and what each item does, apart from AppKit:
//! the same items as the Tauri app's (`tray/menu.rs`), Recent chats among
//! them.

use std::cmp::Reverse;
use strum::{AsRefStr, EnumString};
use thingy_desktop_core::{center::CenterTarget, state::LinkState};
use thingy_proto::Session;

/// Chats listed under Recent.
pub(super) const RECENT: usize = 5;
/// Menu ids of Recent's items start with this, then the chat's id.
const CHAT_ITEM: &str = "chat:";

/// The app's own items, by menu id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumString, AsRefStr)]
#[strum(serialize_all = "kebab-case")]
pub(super) enum TrayItem {
    OpenCenter,
    OpenBar,
    Hotkey,
    Status,
    New,
    Memories,
    Routines,
    Skills,
    Apps,
    Link,
    ReportProblem,
    Settings,
    CheckUpdate,
    ShowLogs,
    Quit,
}

/// A chat under Recent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RecentChat {
    pub id: String,
    pub title: String,
}

/// What the menu shows: the link to the server and the latest chats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrayState {
    pub link: LinkState,
    pub signed_out: bool,
    pub recent: Vec<RecentChat>,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            link: LinkState::Unlinked,
            signed_out: false,
            recent: Vec::new(),
        }
    }
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Entry {
    Item {
        item: TrayItem,
        title: &'static str,
        enabled: bool,
        keys: Option<&'static str>,
    },
    /// The Recent submenu, greyed out while empty.
    Recent(Vec<RecentChat>),
    Separator,
}

/// What a click on a menu item picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pick {
    Item(TrayItem),
    Chat(String),
}

impl Pick {
    /// The pick behind menu id `id`, if it is one of the tray's.
    pub fn parse(id: &str) -> Option<Self> {
        match id.strip_prefix(CHAT_ITEM) {
            Some(chat) => Some(Self::Chat(chat.to_owned())),
            None => id.parse().ok().map(Self::Item),
        }
    }
}

/// The menu id of a chat under Recent.
pub(super) fn chat_id(chat: &RecentChat) -> String {
    format!("{CHAT_ITEM}{}", chat.id)
}

/// The newest `RECENT` chats, by when they last changed: the server lists
/// pinned chats first.
pub(super) fn recent(mut chats: Vec<Session>) -> Vec<RecentChat> {
    chats.sort_by_key(|chat| Reverse(chat.updated_at));
    chats.truncate(RECENT);
    chats
        .into_iter()
        .map(|chat| RecentChat {
            title: if chat.title.is_empty() {
                "New chat".to_owned()
            } else {
                chat.title
            },
            id: chat.id,
        })
        .collect()
}

impl TrayState {
    pub fn linked(&self) -> bool {
        self.link == LinkState::Linked
    }

    /// The menu's lines, top to bottom.
    pub fn entries(&self) -> Vec<Entry> {
        let item = |item, title, keys| Entry::Item {
            item,
            title,
            enabled: true,
            keys,
        };
        let line = |item, title| Entry::Item {
            item,
            title,
            enabled: false,
            keys: None,
        };
        let status = match self.link {
            LinkState::Linked => "Linked to your phone",
            LinkState::Unlinked if self.signed_out => "Signed out of the Thingy server",
            LinkState::Unlinked => "No subscription",
            LinkState::Revoked => "Removed from the account",
        };
        let mut entries = vec![
            item(TrayItem::OpenCenter, "Open Thingy", None),
            item(TrayItem::OpenBar, "Quick chat", None),
            // A menu shortcut cannot show a double tap.
            line(TrayItem::Hotkey, "Or press Option twice, anywhere"),
            Entry::Separator,
            line(TrayItem::Status, status),
            Entry::Separator,
        ];

        // Without a subscription the assistant's items are not there at all.
        if self.linked() {
            entries.extend([
                item(TrayItem::New, "New chat", Some("CmdOrCtrl+N")),
                Entry::Recent(self.recent.clone()),
                item(TrayItem::Memories, "Memories", Some("CmdOrCtrl+M")),
                item(TrayItem::Routines, "Routines", Some("CmdOrCtrl+J")),
                item(TrayItem::Skills, "Skills", Some("CmdOrCtrl+L")),
                item(TrayItem::Apps, "Apps", None),
                Entry::Separator,
            ]);
        } else {
            let title = if self.signed_out {
                "Sign in"
            } else {
                "Subscription"
            };
            entries.push(item(TrayItem::Link, title, None));
        }

        entries.extend([
            item(TrayItem::ReportProblem, "Report a Problem", None),
            item(TrayItem::Settings, "Settings", Some("CmdOrCtrl+,")),
            // Sparkle shows a waiting download in its own window when asked.
            item(TrayItem::CheckUpdate, "Check for Updates", None),
            item(TrayItem::ShowLogs, "Show Logs", None),
            Entry::Separator,
            item(TrayItem::Quit, "Quit Thingy", Some("CmdOrCtrl+Q")),
        ]);
        entries
    }
}

/// What a pick does.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Command {
    /// The main window, on `target` when there is one.
    Open(Option<CenterTarget>),
    CheckUpdate,
    ShowLogs,
    Quit,
    Nothing,
}

/// What `pick` does while the menu shows `state`.
pub(super) fn command(pick: &Pick, state: &TrayState) -> Command {
    let item = match pick {
        Pick::Chat(id) => {
            return Command::Open(Some(CenterTarget::Chat {
                session: id.parse().ok(),
            }));
        }
        Pick::Item(item) => *item,
    };

    // Without a subscription only Settings, where it is signed in, and
    // Report a Problem open their view.
    match tray_target(item) {
        Some(target)
            if state.linked()
                || matches!(target, CenterTarget::Settings | CenterTarget::Report) =>
        {
            return Command::Open(Some(target));
        }
        Some(_) => return Command::Open(None),
        None => {}
    }

    match item {
        // The bar is not drawn here yet; the window stands in for it.
        TrayItem::OpenCenter | TrayItem::OpenBar => Command::Open(None),
        TrayItem::New if state.linked() => {
            Command::Open(Some(CenterTarget::Chat { session: None }))
        }
        TrayItem::CheckUpdate => Command::CheckUpdate,
        TrayItem::ShowLogs => Command::ShowLogs,
        TrayItem::Quit => Command::Quit,
        _ => Command::Nothing,
    }
}

/// The window view a tray item opens, if it opens one.
fn tray_target(item: TrayItem) -> Option<CenterTarget> {
    match item {
        TrayItem::Apps => Some(CenterTarget::Apps),
        TrayItem::Memories => Some(CenterTarget::Memories),
        TrayItem::Routines => Some(CenterTarget::Routines),
        TrayItem::Skills => Some(CenterTarget::Skills),
        TrayItem::Settings | TrayItem::Link => Some(CenterTarget::Settings),
        TrayItem::ReportProblem => Some(CenterTarget::Report),
        _ => None,
    }
}
