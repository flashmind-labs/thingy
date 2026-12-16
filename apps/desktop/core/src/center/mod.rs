//! The command center without its window: the views a window can be sent
//! to, and the lists kept for the next launch.

pub mod view_cache;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A view of the window that the bar, the tray or another window can hand
/// over to. `Chat { session: None }` is a new chat.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CenterTarget {
    Chat {
        session: Option<Uuid>,
    },
    Chats,
    Memories,
    Routines,
    Skills,
    Apps,
    Settings,
    Group {
        id: String,
    },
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
