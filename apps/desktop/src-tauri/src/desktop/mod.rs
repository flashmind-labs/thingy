//! The assistant using this Mac: the app dials its server's desktop link
//! and serves the sessions the server opens on it (`thingy_desktop_core::desktop`),
//! with the overlay that shows the work and offers Stop. Only a Mac dials;
//! elsewhere the commands answer that nothing is running.

pub(crate) mod commands;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod link;
mod overlay;

pub(crate) use link::DesktopLink;
#[cfg(target_os = "macos")]
pub(crate) use overlay::make_windows;
pub(crate) use overlay::{ACCESS_EVENT, STRIP, ScreenOverlay};
pub(crate) use thingy_desktop_core::desktop::{
    Connector, Desktop, chrome, hands, pointer, run_here, screen, serve, watch,
};
#[cfg(target_os = "macos")]
use thingy_desktop_core::desktop::{escape, takeover};
