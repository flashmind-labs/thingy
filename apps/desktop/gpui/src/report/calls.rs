//! What the sheet asks of the core. A `driver` build checks the sheet
//! without sending anything: sending, the issue and opening a link are
//! stand-ins there, and `THINGY_GPUI_FAIL=send` or `issue` makes one fail.

use crate::link::Link;
use std::future::Future;
use thingy_desktop_core::report::{self, Sent};
use thingy_report::{Draft, Manifest, Period};

/// This computer's share of the report for `period`.
pub fn collect(link: &Link, period: Period) -> impl Future<Output = Result<Draft, String>> + use<> {
    link.call(move |thingy| async move { thingy.report_collect(period).await })
}

/// The issue's title and body, as opening it would.
pub fn issue_text(manifest: &Manifest, reference: &str) -> Result<String, String> {
    report::report_issue_text(manifest, reference).map_err(|e| e.to_string())
}

#[cfg(not(feature = "driver"))]
pub fn send(
    link: &Link,
    draft: Draft,
    text: String,
) -> impl Future<Output = Result<Sent, String>> + use<> {
    link.call(move |thingy| async move { thingy.report_send(draft, text).await })
}

#[cfg(not(feature = "driver"))]
pub fn open_issue(
    link: &Link,
    manifest: Manifest,
    reference: String,
) -> impl Future<Output = Result<String, String>> + use<> {
    link.call(move |_| async move { report::open_report_issue(&manifest, &reference).await })
}

#[cfg(not(feature = "driver"))]
pub fn open_url(url: &str) {
    if let Err(e) = thingy_desktop_core::platform::open_url(url) {
        log::warn!("opening the issue: {e}");
    }
}

#[cfg(feature = "driver")]
pub use stand_in::{open_issue, open_url, send};

#[cfg(feature = "driver")]
mod stand_in {
    use super::*;
    use std::time::Duration;
    use thingy_desktop_core::error::DesktopError;

    /// Long enough to see the step that waits.
    const PAUSE: Duration = Duration::from_millis(1500);

    fn fails(step: &str) -> bool {
        std::env::var("THINGY_GPUI_FAIL").is_ok_and(|failing| failing == step)
    }

    /// A reference and, unless `THINGY_GPUI_GH=0`, the issue on offer.
    pub fn send(
        link: &Link,
        _: Draft,
        _: String,
    ) -> impl Future<Output = Result<Sent, String>> + use<> {
        link.call(move |_| async move {
            tokio::time::sleep(PAUSE).await;

            if fails("send") {
                return Err(DesktopError::BadRequest(
                    "This computer's clock is off by 12 minutes; set it right and send again."
                        .into(),
                ));
            }

            Ok(Sent {
                reference: "R-7K2Q-D4XM".into(),
                gh: std::env::var("THINGY_GPUI_GH").map_or(true, |gh| gh != "0"),
            })
        })
    }

    pub fn open_issue(
        link: &Link,
        _: Manifest,
        _: String,
    ) -> impl Future<Output = Result<String, String>> + use<> {
        link.call(move |_| async move {
            tokio::time::sleep(PAUSE).await;

            if fails("issue") {
                return Err(DesktopError::BadRequest(
                    "the report was sent, but the GitHub issue did not open: gh did not finish in time"
                        .into(),
                ));
            }

            Ok("https://github.com/example/thingy/issues/1".into())
        })
    }

    pub fn open_url(url: &str) {
        log::info!("a driver build does not open {url}");
    }
}
