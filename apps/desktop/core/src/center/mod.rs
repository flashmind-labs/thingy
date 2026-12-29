//! The command center without its window: the views a window can be sent
//! to, and the lists kept for the next launch.

pub mod view_cache;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A view of the window that the bar, the tray or another window can hand
/// over to. `Chat { session: None, bot_id: None }` is a new chat.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CenterTarget {
    Chat {
        session: Option<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot_id: Option<Uuid>,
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
        }
    }

    /// Whether this target represents a page worth restoring on the next launch.
    pub fn is_restorable(&self) -> bool {
        !matches!(
            self,
            Self::Settings | Self::Notice { .. } | Self::Ask { .. } | Self::Report
        )
    }
}
