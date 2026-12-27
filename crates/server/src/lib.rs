//! thingy-server: the agent server behind the Thingy apps. `main.rs` starts it; `app::App` is the hub
//! every request handler (`api`) and background task reaches the rest through.

pub mod account;
pub mod agent;
pub mod api;
pub mod app;
pub mod apps;
pub mod browser;
pub mod config;
mod documents;
pub mod memory;
pub mod push;
pub mod reports;
pub mod routines;
pub mod store;
pub mod tools;
pub mod vault;
pub mod voice;

pub use thingy_proto as protocol;

pub type AsyncMutex<T> = tokio::sync::Mutex<T>;

/// Locks `mutex`, taking its value as it is when a holder panicked: the
/// state the server guards with plain mutexes stays usable after a panic.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
