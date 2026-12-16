//! The app on this computer: its log, the login `PATH`, its metrics and
//! resource use, and opening web links.

pub mod energy;
pub mod logfile;
#[cfg(unix)]
pub mod login_path;
pub mod metrics;

use crate::error::{DesktopError, Result};

/// Opens a web link in the browser. Anything else is refused.
pub fn open_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(DesktopError::BadRequest("only web links open".into()));
    }

    open::that_detached(url).map_err(anyhow::Error::from)?;
    Ok(())
}
