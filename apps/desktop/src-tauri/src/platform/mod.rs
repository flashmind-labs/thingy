//! The desktop app: its log, login `PATH`, metrics and updates.

pub(crate) mod energy;
mod open;
pub(crate) use open::{open, reveal};

pub(crate) mod logfile;
#[cfg(unix)]
pub(crate) mod login_path;
pub(crate) mod metrics;
#[cfg(not(target_os = "macos"))]
pub(crate) mod update;
#[cfg(target_os = "macos")]
#[path = "update_macos.rs"]
pub(crate) mod update;
