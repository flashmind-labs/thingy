//! The assistant using this Mac: the sessions the server opens on the
//! app's desktop link (`thingy_proto::desktop`) and the hands that carry
//! them out. The overlay that shows the work is the shell's, through
//! `Overlay`. Only a Mac has hands; elsewhere every request answers that it
//! cannot.

pub mod background;
mod brew;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod chrome;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod escape;
mod files;
pub mod hands;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod instant;
pub mod journal;
mod mcp;
pub mod presses;
pub mod privacy;
pub mod session;
pub mod sessions;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod sharing;
mod shell;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod tables;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod takeover;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod tree;
mod tunnel;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod watch;

#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod sight;

pub use hands::{pointer, run_here, screen};
pub use session::{Connector, Desktop, Ending, Overlay, Place, SessionId, serve};

/// The overlay windows' title. Screenshots leave out every Thingy window.
pub const TITLE: &str = "Thingy at work";

#[cfg(test)]
#[path = "../tests/desktop_session.rs"]
mod tests;
