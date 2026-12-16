//! The commands the Report a problem sheet calls: collect a draft from this
//! Mac's log, send it, and open the GitHub issue with the user's own `gh`.
//! The work is the core's (`report`).

use crate::{error::Result, thingy::Service};
use thingy_desktop_core::report::{self, Sent};
use thingy_report::{Draft, Manifest, Period};

/// This Mac's share of the report for `period`, redacted, with no text yet:
/// the text is added at send time.
#[tauri::command]
pub async fn report_collect(thingy: Service<'_>, period: Period) -> Result<Draft> {
    thingy.report_collect(period).await
}

/// Sends `draft` with `text`, signed by this Mac's key, straight to the
/// report endpoint.
#[tauri::command]
pub async fn report_send(thingy: Service<'_>, draft: Draft, text: String) -> Result<Sent> {
    thingy.report_send(draft, text).await
}

/// Opens the public issue for a sent report and returns its URL.
#[tauri::command]
pub async fn report_issue(manifest: Manifest, reference: String) -> Result<String> {
    report::open_report_issue(&manifest, &reference).await
}

/// The issue's title and body, as `report_issue` would open it.
#[tauri::command]
pub fn report_issue_text(manifest: Manifest, reference: String) -> Result<String> {
    report::report_issue_text(&manifest, &reference)
}
