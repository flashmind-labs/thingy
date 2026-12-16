//! The command center: its window, its app menu, the view it opens on,
//! the views kept for the next launch and which chat it shows.

pub(crate) mod app_menu;
pub(crate) mod shown;
pub(crate) mod targets;
pub(crate) use thingy_desktop_core::center::view_cache;
pub(crate) mod window;

pub(crate) use shown::{Chat, Seen, Showing, Shown, on_screen, remember_for};
pub(crate) use targets::{CenterTarget, Pending, open_on};
pub(crate) use window::{closed, hide_on_close, is_center, open};
