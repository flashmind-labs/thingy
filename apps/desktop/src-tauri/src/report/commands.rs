//! The commands the Report a problem sheet calls: collect a draft from this
//! Mac's log, send it, and open the GitHub issue with the user's own `gh`.
//! Sending signs with the device key and needs no server link.

use crate::{
    beep::Service,
    error::{DesktopError, Result},
    platform::logfile,
};
use anyhow::Context;
use beep_mesh::DeviceKind;
use beep_proto::node::report::MAX_BYTES;
use beep_report::{
    Answer, BundleError, Draft, Manifest, Period, Sender, Share, draft, find_gh, gh_signed_in,
    issue, open_issue, redact, send, server_url, zip,
};
use serde::Serialize;
use std::{
    env::{self, consts::OS},
    ffi::OsStr,
    path::{Path, PathBuf},
};
use sysinfo::System;
use tauri::async_runtime::spawn_blocking;

/// Where Homebrew and installers put tools, for an app that did not get
/// the login shell's `PATH`.
#[cfg(unix)]
const TOOL_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// A sent report, as the sheet reads it.
#[derive(Debug, Serialize)]
pub(crate) struct Sent {
    reference: String,
    /// Whether `gh` is here and signed in, so the sheet offers the issue.
    gh: bool,
}

/// This Mac's share of the report for `period`, redacted, with no text yet:
/// the text is added at send time.
#[tauri::command]
pub async fn report_collect(beep: Service<'_>, period: Period) -> Result<Draft> {
    let since = period.since_now();
    let id = beep.id();
    let status = format!("link: {:?}", beep.link_state());
    let sender = Sender {
        id,
        mesh: None,
        app: "desktop",
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    // Reading the log and running the redaction's regexes over it: off the async workers.
    let draft = spawn_blocking(move || {
        // A log that cannot be read still leaves the rest worth sending.
        let log = logfile::window(since, usize::try_from(MAX_BYTES).unwrap_or(usize::MAX))
            .unwrap_or_else(|e| format!("the log could not be read: {e}"));
        let share = Share {
            id,
            name: crate::beep::identity::computer_name(),
            kind: DeviceKind::Desktop,
            answer: Answer::Answered,
            log,
            status,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            os: OS.to_owned(),
            os_version: System::long_os_version().unwrap_or_default(),
        };
        draft("", period, since, sender, vec![share])
    })
    .await?;
    Ok(draft.map_err(anyhow::Error::from)?)
}

/// Sends `draft` with `text`, signed by this Mac's key, straight to the
/// report endpoint.
#[tauri::command]
pub async fn report_send(beep: Service<'_>, draft: Draft, text: String) -> Result<Sent> {
    // Redacting every file again and deflating them is CPU work: off the async workers.
    let body = spawn_blocking(move || -> Result<Vec<u8>, BundleError> {
        let mut draft = draft;
        draft.manifest.text = redact(&text)?;
        zip(&draft)
    })
    .await?
    .map_err(anyhow::Error::from)?;
    let url = server_url().map_err(anyhow::Error::from)?;
    let receipt = send(&url, body, &beep.device_key())
        .await
        .map_err(anyhow::Error::from)?;
    Ok(Sent {
        reference: receipt.reference,
        gh: signed_in(gh()).await.is_some(),
    })
}

/// Opens the public issue for a sent report and returns its URL.
#[tauri::command]
pub async fn report_issue(manifest: Manifest, reference: String) -> Result<String> {
    let gh = gh().ok_or_else(|| DesktopError::BadRequest("gh is not installed".into()))?;
    let issue = issue(&manifest, &reference).map_err(anyhow::Error::from)?;
    Ok(open_issue(&gh, &issue)
        .await
        .context("the report was sent, but the GitHub issue did not open")?)
}

/// The issue's title and body, as `report_issue` would open it.
#[tauri::command]
pub fn report_issue_text(manifest: Manifest, reference: String) -> Result<String> {
    let issue = issue(&manifest, &reference).map_err(anyhow::Error::from)?;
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
#[path = "../tests/report_commands.rs"]
mod tests;
