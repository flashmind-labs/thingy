//! The tray icon and its menu, with the Recent chats.
//! Entry points: `install`, `refresh`, `became_linked`.

mod menu;

#[cfg(not(target_os = "windows"))]
pub(crate) use menu::REPORT;
pub(crate) use menu::{Recent, became_linked, install, refresh, refresh_recent};
