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
mod invisible;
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

/// Reads `lock`, as [`lock`] does.
pub(crate) fn read<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Writes `lock`, as [`lock`] does.
pub(crate) fn write<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes `key` out of `map` when dropped, however the wait for it ends.
pub(crate) struct Removed<'a, V> {
    pub(crate) map: &'a std::sync::Mutex<std::collections::HashMap<String, V>>,
    pub(crate) key: &'a str,
}

impl<V> Drop for Removed<'_, V> {
    fn drop(&mut self) {
        lock(self.map).remove(self.key);
    }
}
