//! Watchers: agents that read a finished conversation or task for memories and skills.
//! Each keeps its own place per chat, so nothing is read twice and restarts resume.

mod config;
mod gate;
pub(crate) mod memory;
pub(crate) mod runner;
mod skills;
#[cfg(test)]
pub(crate) mod testing;
mod transcript;
pub(crate) mod trigger;

pub use config::{WatcherConfig, WatchersConfig};
pub use runner::{Hub, Settings, TimingSettings, WatcherSettings, start};
pub(crate) use trigger::{ChatActivity, WatcherState};

use crate::protocol::AgentName;
use strum::{EnumString, IntoStaticStr};

/// Each watcher, by the name its place is kept under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum WatcherKind {
    Memory,
    Skills,
}

impl From<WatcherKind> for AgentName {
    fn from(kind: WatcherKind) -> Self {
        match kind {
            WatcherKind::Memory => Self::MemoryWatcher,
            WatcherKind::Skills => Self::SkillWatcher,
            WatcherKind::Improvement => Self::ImprovementWatcher,
        }
    }
}

impl WatcherKind {
    pub const ALL: [WatcherKind; 2] = [Self::Memory, Self::Skills];
}
