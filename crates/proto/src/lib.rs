//! The Thingy wire: the app protocol (messages, framing, client) and the link
//! that signs a device in.
//!
//! Each request is a struct declared in `requests!` with its op and reply
//! type, sent over HTTP (see `http`). Enums made with `wire_enum!` encode as
//! `[op, field...]`; structs encode with their field names.
#[cfg(test)]
#[macro_use]
mod compat;
#[macro_use]
mod macros;

mod account;
mod agents;
mod apps;
mod assistant;
mod browser;
mod chat;
pub mod desktop;
mod error;
#[cfg(feature = "https")]
pub mod https;
pub mod link;
mod listeners;
#[cfg(feature = "logging")]
pub mod logging;
mod machines;
mod metrics;
pub mod names;
pub mod node;
pub mod owner;
mod projects;
pub mod report;
mod requests;
pub mod secret;
mod share;
mod transport;
mod urls;

pub use account::*;
pub use agents::*;
pub use apps::*;
pub use assistant::*;
pub use browser::*;
pub use chat::*;
pub use error::*;
pub use flashmind_types::ReasoningLevel;
pub use listeners::*;
pub use machines::*;
pub use metrics::*;
pub use projects::*;
pub use requests::*;
pub use secret::SecretText;
pub use share::*;
pub use transport::*;
pub use urls::*;
