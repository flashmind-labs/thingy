//! One machine's part of a report: its log, how it answered and what it runs.

use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use strum::{Display, IntoStaticStr};

/// The most log bytes a share keeps.
pub const MAX_LOG: usize = 1024 * 1024;

/// What kind of machine a share came from. Reports sent before the app was
/// the assistant alone also name nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Display, IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum DeviceKind {
    Node,
    Desktop,
}

/// How a machine answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Answered,
    /// It gave its log only.
    OlderNode,
    Offline {
        reason: String,
    },
    /// It did not answer in time.
    Silent,
    Failed {
        reason: String,
    },
}

impl Answer {
    /// How the answer reads to the person sending the report.
    pub fn label(&self) -> String {
        match self {
            Answer::Answered => "answered".to_owned(),
            Answer::OlderNode => "older node".to_owned(),
            Answer::Offline { .. } => "offline".to_owned(),
            Answer::Silent => "did not answer".to_owned(),
            Answer::Failed { reason } => format!("failed: {reason}"),
        }
    }
}

/// One machine's part of a report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Share {
    pub id: EndpointId,
    pub name: String,
    pub kind: DeviceKind,
    pub answer: Answer,
    pub log: String,
    pub status: String,
    pub version: String,
    pub os: String,
    pub os_version: String,
}

/// The newest whole lines of `log` that fit in `max` bytes.
pub(crate) fn newest_lines(log: String, max: usize) -> String {
    if log.len() <= max {
        return log;
    }

    let from = log.len() - max;
    // A line starts right after a newline; one longer than `max` is dropped.
    match log.as_bytes()[from - 1..].iter().position(|&b| b == b'\n') {
        Some(newline) => log[from + newline..].to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
#[path = "tests/share.rs"]
mod tests;
