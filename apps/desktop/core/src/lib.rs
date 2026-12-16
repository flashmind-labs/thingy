//! The part of Thingy desktop that no window toolkit owns: this computer's
//! key, what the app keeps between launches, the assistant's address and
//! the way to reach the server, the errors calls end with and the events
//! the windows hear. The Tauri app and the GPUI app both build on it.

pub mod address;
pub mod desktop;
pub mod error;
pub mod events;
pub mod identity;
pub mod link;
pub mod state;
