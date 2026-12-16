//! Report a Problem: this computer's log and status, looked over, then sent
//! to Thingy and, when the user's `gh` is signed in, opened as an issue.
//! Sending signs with the device key and needs no server link.

use crate::{
    error::{DesktopError, Result},
    identity::computer_name,
    platform::logfile,
    thingy::Thingy,
};
use anyhow::Context;
use serde::Serialize;
use std::{
    env::{self, consts::OS},
    ffi::OsStr,
    path::{Path, PathBuf},
};
use sysinfo::System;
use thingy_report::{
    Answer, BundleError, DeviceKind, Draft, MAX_LOG, Manifest, Period, Sender, Share, draft,
    find_gh, gh_signed_in, issue, open_issue, redact, send, server_url, zip,
};
use tokio::task::spawn_blocking;

/// Where Homebrew and installers put tools, for an app that did not get
/// the login shell's `PATH`.
#[cfg(unix)]
const TOOL_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// A sent report, as the sheet reads it.
#[derive(Debug, Serialize)]
pub struct Sent {
    pub reference: String,
    /// Whether `gh` is here and signed in, so the sheet offers the issue.
    pub gh: bool,
}

impl Thingy {
    /// This computer's share of the report for `period`, redacted, with no
    /// text yet: the text is added at send time.
    pub async fn report_collect(&self, period: Period) -> Result<Draft> {
        let since = period.since_now();
        let id = self.id();
        let status = format!("link: {:?}", self.link_state());
        let version = self.version();
        let sender = Sender {
            id,
            mesh: None,
            app: "desktop",
            app_version: version.to_owned(),
        };
        // Reading the log and running the redaction's regexes over it: off the async workers.
        let draft = spawn_blocking(move || {
            // A log that cannot be read still leaves the rest worth sending.
            let log = logfile::window(since, MAX_LOG)
                .unwrap_or_else(|e| format!("the log could not be read: {e}"));
            let share = Share {
                id,
                name: computer_name(),
                kind: DeviceKind::Desktop,
                answer: Answer::Answered,
                log,
                status,
                version: version.to_owned(),
                os: OS.to_owned(),
                os_version: System::long_os_version().unwrap_or_default(),
            };
            draft("", period, since, sender, vec![share])
        })
        .await
        .map_err(anyhow::Error::from)?;
        Ok(draft.map_err(anyhow::Error::from)?)
    }

    /// Sends `draft` with `text`, signed by this computer's key, straight to
    /// the report endpoint.
    pub async fn report_send(&self, draft: Draft, text: String) -> Result<Sent> {
        // Redacting every file again and deflating them is CPU work: off the async workers.
        let body = spawn_blocking(move || -> Result<Vec<u8>, BundleError> {
            let mut draft = draft;
            draft.manifest.text = redact(&text)?;
            zip(&draft)
        })
        .await
        .map_err(anyhow::Error::from)?
        .map_err(anyhow::Error::from)?;
        let url = server_url().map_err(anyhow::Error::from)?;
        let receipt = send(&url, body, &self.device_key())
            .await
            .map_err(anyhow::Error::from)?;
        Ok(Sent {
            reference: receipt.reference,
            gh: signed_in(gh()).await.is_some(),
        })
    }
}

/// Opens the public issue for a sent report and returns its URL.
pub async fn open_report_issue(manifest: &Manifest, reference: &str) -> Result<String> {
    let gh = gh().ok_or_else(|| DesktopError::BadRequest("gh is not installed".into()))?;
    let issue = issue(manifest, reference).map_err(anyhow::Error::from)?;
    Ok(open_issue(&gh, &issue)
        .await
        .context("the report was sent, but the GitHub issue did not open")?)
}

/// The issue's title and body, as `open_report_issue` would open it.
pub fn report_issue_text(manifest: &Manifest, reference: &str) -> Result<String> {
    let issue = issue(manifest, reference).map_err(anyhow::Error::from)?;
    Ok(format!("{}\n\n{}", issue.title, issue.body))
}

/// `gh` on the login `PATH` or in the usual tool folders.
fn gh() -> Option<PathBuf> {
    find_tool("gh").or_else(find_gh)
}

/// `gh` when it is signed in to GitHub.
async fn signed_in(gh: Option<PathBuf>) -> Option<PathBuf> {
    let gh = gh?;
    gh_signed_in(&gh).await.then_some(gh)
}

/// The first `name` on `PATH`, then in the usual tool folders.
fn find_tool(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    tool_dirs(&path, home.as_deref())
        .into_iter()
        .find_map(|dir| which::which_in(name, Some(dir.as_os_str()), ".").ok())
}

/// Where to look for a tool: `PATH` first, then Homebrew's folders and
/// `~/.local/bin`, which an app opened from Finder may not have.
fn tool_dirs(path: &OsStr, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect();
    #[cfg(unix)]
    let system_dirs = TOOL_DIRS;
    #[cfg(windows)]
    let system_dirs: &[&str] = &[];
    let extra = system_dirs
        .iter()
        .map(PathBuf::from)
        .chain(home.map(|home| home.join(".local/bin")));
    for dir in extra {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }

    dirs
}

#[cfg(test)]
#[path = "tests/report.rs"]
mod tests;
