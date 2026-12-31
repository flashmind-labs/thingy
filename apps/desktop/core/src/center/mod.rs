//! The command center without its window: the views a window can be sent
//! to, and the lists kept for the next launch.

pub mod view_cache;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A file in a chat to open immediately in the window's side panel.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
pub struct CenterPanelFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opens: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// A code block in a chat to open immediately in the window's side panel.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
pub struct CenterPanelCode {
    pub id: String,
    pub title: String,
    pub language: String,
    pub source: String,
}

/// A view of the window that the bar, the tray or another window can hand
/// over to. `Chat { session: None, bot_id: None, panel: None, code: None }` is a new chat.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CenterTarget {
    Chat {
        session: Option<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot_id: Option<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        panel: Option<CenterPanelFile>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<CenterPanelCode>,
    },
    Dashboard {
        id: Uuid,
    },
    Chats,
    Profile,
    Memories,
    Routines,
    Skills,
    Bots,
    Highlights,
    Apps,
    Settings,
    /// The notifications pane, with alert `session` opened when there is one.
    Notice {
        session: Option<Uuid>,
    },
    /// A new chat that starts with `prompt`.
    Ask {
        prompt: String,
    },
    /// The Report a problem sheet, over the page on screen.
    Report,
}

impl CenterTarget {
    /// A blank new chat.
    pub fn new_chat() -> Self {
        Self::Chat {
            session: None,
            bot_id: None,
            panel: None,
            code: None,
        }
    }

    /// The view worth restoring on the next launch, stripped of one-shot side-panel handoffs.
    pub fn restorable(&self) -> Option<Self> {
        match self {
            Self::Settings | Self::Notice { .. } | Self::Ask { .. } | Self::Report => None,
            Self::Chat {
                session, bot_id, ..
            } => Some(Self::Chat {
                session: *session,
                bot_id: *bot_id,
                panel: None,
                code: None,
            }),
            other => Some(other.clone()),
        }
    }

    /// Whether this target represents a page worth restoring on the next launch.
    pub fn is_restorable(&self) -> bool {
        self.restorable().is_some()
    }
}
