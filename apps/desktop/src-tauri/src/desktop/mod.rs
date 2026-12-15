//! The assistant using this Mac: the app dials its server's desktop link
//! (`thingy_proto::desktop`) and serves the sessions the server opens on it,
//! with the overlay that shows the work and offers Stop. Only a Mac dials;
//! elsewhere the commands answer that nothing is running.

mod brew;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod chrome;
pub(crate) mod commands;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod escape;
mod hands;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod link;
mod overlay;
mod session;
mod shell;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod tables;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod takeover;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod tree;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod watch;

#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod sight;

pub(crate) use hands::{pointer, run_here, screen};
pub(crate) use link::DesktopLink;
#[cfg(target_os = "macos")]
pub(crate) use overlay::make_windows;
pub(crate) use overlay::{ACCESS_EVENT, STRIP, ScreenOverlay};
pub(crate) use session::{Connector, Desktop};

#[cfg(test)]
#[path = "../tests/desktop_session.rs"]
mod tests;
