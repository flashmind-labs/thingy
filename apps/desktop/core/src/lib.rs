//! The part of Thingy desktop that no window toolkit owns: this computer's
//! key, what the app keeps between launches, the assistant's address and
//! the way to reach the server, the server it can run on this Mac, the
//! connection itself with its chats and runs, the errors calls end with,
//! the events the windows hear, the assistant's use of the Mac, live voice
//! and the avatar without their windows, the account's settings and apps,
//! problem reports, and the app's log, login `PATH` and metrics. The Tauri
//! app and the GPUI app both build on it.

pub mod address;
pub mod approvals;
pub mod center;
pub mod chat;
pub mod desktop;
pub mod error;
pub mod events;
pub mod identity;
pub mod link;
pub mod local;
pub mod notices;
pub mod palette;
pub mod platform;
pub mod report;
pub mod settings;
pub mod state;
pub mod thingy;
pub mod voice;
