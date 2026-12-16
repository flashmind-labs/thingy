//! What the screen asks of the core. A `driver` build checks the screen
//! without linking anything: connecting and opening the website are
//! stand-ins there, and `THINGY_GPUI_FAIL=connect` makes connecting fail.

use crate::link::Link;
use std::future::Future;
use thingy_desktop_core::address::AssistantAddress;

/// Opens the website where the person creates an assistant.
#[cfg(not(feature = "driver"))]
pub fn create() -> Result<(), String> {
    use thingy_desktop_core::{link::assistant_site, platform::open_url};

    let site = assistant_site().map_err(|e| e.to_string())?;
    open_url(site.as_str()).map_err(|e| e.to_string())
}

/// Talks to the assistant at `address` from now on and saves it, then tells
/// the core's listeners. Gives whether the app moved to another server.
#[cfg(not(feature = "driver"))]
pub fn connect(
    link: &Link,
    address: AssistantAddress,
) -> impl Future<Output = Result<bool, String>> + use<> {
    use thingy_desktop_core::events::CoreEvent;

    link.call(move |thingy| async move {
        let moved = thingy.connect_assistant(address).await?;
        let events = thingy.events();
        events.send(CoreEvent::SignedOut(false));
        events.send(CoreEvent::AssistantConnected(moved));
        Ok(moved)
    })
}

#[cfg(feature = "driver")]
pub fn create() -> Result<(), String> {
    log::info!("a driver build does not open the website");
    Ok(())
}

#[cfg(feature = "driver")]
pub fn connect(
    link: &Link,
    address: AssistantAddress,
) -> impl Future<Output = Result<bool, String>> + use<> {
    use thingy_desktop_core::error::DesktopError;

    link.call(move |_| async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

        if std::env::var("THINGY_GPUI_FAIL").is_ok_and(|failing| failing == "connect") {
            return Err(DesktopError::BadRequest(format!(
                "{address} did not answer: is your assistant running?"
            )));
        }

        Ok(false)
    })
}
