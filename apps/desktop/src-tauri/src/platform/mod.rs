//! The desktop app: its log, login `PATH`, metrics and updates. The log,
//! the login `PATH`, the metrics and the resource sampling are the core's
//! (`platform`); this keeps their commands and what needs the windows.

pub(crate) mod energy;
mod open;
pub(crate) use open::{open, reveal};

pub(crate) mod logfile;
#[cfg(unix)]
pub(crate) use thingy_desktop_core::platform::login_path;
pub(crate) mod metrics;
#[cfg(not(target_os = "macos"))]
pub(crate) mod update;
#[cfg(target_os = "macos")]
#[path = "update_macos.rs"]
pub(crate) mod update;
