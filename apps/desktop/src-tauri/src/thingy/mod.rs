//! The connection to the Thingy server, as the Tauri app uses the core's
//! `Thingy`: signing in, linking to a phone and this Mac's key, and what a
//! run tells the bar and live mode.

pub(crate) mod assistant;
pub(crate) mod connection;
pub(crate) mod devices;
pub(crate) mod identity;
pub(crate) mod location;
mod run;
pub(crate) mod signout;

pub use crate::chat::history::Turn;
pub use run::{RunNews, to_bar};
pub use thingy_desktop_core::thingy::{
    BarEvent, DataImage, Decision, Failure, FileUpload, LinkView, Notices, Retried, SavedPrompt,
    Sent, Thingy, chat_id, qr_svg,
};
pub(crate) use thingy_desktop_core::{address, state};

use std::sync::Arc;
use tauri::State;
use thingy_desktop_core::link::LOCAL_SERVER;

/// Whether the desktop talks to a Thingy server at all. Off, no connection is made and no server
/// is chosen, whatever the saved state or the build says, and the window hides what the server
/// gives (`Status::server`). The code stays, and so do the key and the saved link: turning it on
/// brings the account back. This is the one place that decides it.
pub(crate) const SERVER_ENABLED: bool = true;

/// The server on this computer stands in for an address only in a build made
/// for development, which `just desktop-dev` and the tests run. A released
/// app with no address asks for one on its connect screen.
pub(crate) const LOCAL_DEFAULT: Option<&str> = if cfg!(debug_assertions) || cfg!(test) {
    Some(LOCAL_SERVER)
} else {
    None
};

/// The connection, as a command takes it.
pub type Service<'a> = State<'a, Arc<Thingy>>;
