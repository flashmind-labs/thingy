//! Report a problem: the sheet that collects this computer's log and
//! status, shows what would be sent, sends it and offers the GitHub issue.
//! The window that shows it holds a `ReportSheet` while it is open and
//! drops it on `ReportClosed`.

mod calls;
mod sheet;
mod state;

pub use sheet::{ReportClosed, ReportSheet};

#[cfg(test)]
#[path = "../tests/report.rs"]
mod tests;
