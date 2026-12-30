//! The phone's position for the assistant, while the app is open and the user
//! shares it: on opening the app, before a message, and on a timer.

use super::{Thingy, state::LocationSharing};
use crate::error::{DesktopError, Result};
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};
use tauri::{AppHandle, Manager};
use thingy_desktop_core::thingy::{Fix, LastReport, LocateReason};
use thingy_proto::owner::Owner;
use tokio::time::sleep;

/// Only the phone apps can read a position.
pub(crate) const SUPPORTED: bool = cfg!(any(target_os = "android", target_os = "ios"));
const CHECK: Duration = Duration::from_secs(15 * 60);
/// How long a message waits for the position. A slower one still goes out,
/// for the next message.
const MESSAGE_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Sharing {
    last: LastReport,
    /// One lookup at a time; whoever waited then finds a fresh report.
    looking: Owner<()>,
}

/// Turns sharing on or off. On asks for the permission first and stays off
/// without it. Off deletes the position the server has; with no connection
/// that waits for the next check.
pub(crate) async fn set(app: &AppHandle, thingy: &Arc<Thingy>, on: bool) -> Result<()> {
    if on && !platform::ask(app).await? {
        thingy.location_answered();
        return Err(refused(
            "Allow location for Thingy in the phone's settings, then try again.",
        ));
    }

    thingy.location_answered();
    thingy.set_location_sharing(if on {
        LocationSharing::On
    } else {
        LocationSharing::Deleting
    });
    app.state::<Sharing>().last.clear();
    // With no fix yet, indoors say, sharing stays on and the next check tries again.
    report_quietly(app, thingy, LocateReason::User).await;
    Ok(())
}

/// Asks for the location the first time the linked app runs, so the user need
/// not find the switch in Profile. The answer is final: a phone that refused,
/// or allowed it and then stopped sharing, is not asked again.
async fn ask_once(app: &AppHandle, thingy: &Arc<Thingy>) {
    if !thingy.location_unasked() {
        return;
    }

    match platform::allowed(app).await {
        // Allowed before, so sharing is off because the user stopped it.
        Ok(true) => thingy.location_answered(),
        Ok(false) => {
            if let Err(error) = set(app, thingy, true).await {
                log::info!("location: not shared: {error}");
            }
        }
        // Location is off on the whole phone. The next start asks.
        Err(error) => log::info!("location: unable to ask yet: {error}"),
    }
}

/// Reports the position now and then for as long as the app runs.
pub(crate) async fn follow(app: AppHandle, thingy: Arc<Thingy>) {
    if !SUPPORTED {
        return;
    }

    thingy.until_linked().await;
    ask_once(&app, &thingy).await;
    let mut reason = LocateReason::User;

    loop {
        report_quietly(&app, &thingy, reason).await;
        reason = LocateReason::Timer;
        sleep(CHECK).await;
    }
}

/// The app is in front again.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn resumed(app: &AppHandle) {
    let Some(thingy) = app.try_state::<Arc<Thingy>>() else {
        return;
    };

    start(app, &thingy);
}

/// Brings the position up to date before a message, so "nearby" means here.
pub(crate) async fn before_message(app: &AppHandle, thingy: &Arc<Thingy>) {
    if !SUPPORTED || !thingy.shares_location() {
        return;
    }

    let lookup = start(app, thingy);

    if tokio::time::timeout(MESSAGE_WAIT, lookup).await.is_err() {
        log::debug!("location: the message goes out before the position");
    }
}

fn start(app: &AppHandle, thingy: &Arc<Thingy>) -> tauri::async_runtime::JoinHandle<()> {
    let (app, thingy) = (app.clone(), Arc::clone(thingy));
    tauri::async_runtime::spawn(async move {
        report_quietly(&app, &thingy, LocateReason::User).await;
    })
}

async fn report_quietly(app: &AppHandle, thingy: &Arc<Thingy>, reason: LocateReason) {
    if let Err(error) = report(app, thingy, reason).await {
        log::warn!("location: unable to update the position: {error}");
    }
}

async fn report(app: &AppHandle, thingy: &Arc<Thingy>, reason: LocateReason) -> Result<()> {
    let (looker, thingy) = (app.clone(), Arc::clone(thingy));
    app.state::<Sharing>()
        .looking
        .run(move |()| Box::pin(async move { look(&looker, &thingy, reason).await }))
        .await
}

async fn look(app: &AppHandle, thingy: &Thingy, reason: LocateReason) -> Result<()> {
    let sharing = app.state::<Sharing>();

    if !thingy.linked() {
        return Ok(());
    }

    match thingy.location_sharing() {
        LocationSharing::Off => return Ok(()),
        // In its turn, so a report on its way cannot land after it.
        LocationSharing::Deleting => return thingy.delete_location().await,
        LocationSharing::On if !sharing.last.stale(SystemTime::now()) => return Ok(()),
        LocationSharing::On => {}
    }

    let fix = platform::position(app).await?;

    // Sharing can go off during the lookup.
    if !thingy.shares_location() || !sharing.last.worth_sending(fix, reason) {
        return Ok(());
    }

    thingy.report_location(fix).await?;
    sharing.last.note(fix, SystemTime::now());
    Ok(())
}

fn refused(message: &str) -> DesktopError {
    DesktopError::BadRequest(message.to_owned())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod platform {
    use super::{AppHandle, DesktopError, Fix, Result, refused};
    use anyhow::Context;
    use tauri::plugin::PermissionState;
    use tauri_plugin_geolocation::{
        Geolocation, GeolocationExt, PermissionStatus, PositionOptions,
    };

    const TIMEOUT_MS: u32 = 10_000;
    const MAX_AGE_MS: u32 = 60_000;

    /// Asks for the permission if the phone has not, and says whether the
    /// app has it. Approximate is enough.
    pub(super) async fn ask(app: &AppHandle) -> Result<bool> {
        status(app, |location| location.request_permissions(None)).await
    }

    /// Whether the app has the permission, without asking.
    pub(super) async fn allowed(app: &AppHandle) -> Result<bool> {
        status(app, |location| location.check_permissions()).await
    }

    async fn status(
        app: &AppHandle,
        read: impl FnOnce(
            &Geolocation<tauri::Wry>,
        ) -> tauri_plugin_geolocation::Result<PermissionStatus>
        + Send
        + 'static,
    ) -> Result<bool> {
        let status = blocking(app, read).await.map_err(|error| {
            log::warn!("location: unable to read the permission: {error}");
            refused("Turn on location on the phone, then try again.")
        })?;

        Ok([status.location, status.coarse_location].contains(&PermissionState::Granted))
    }

    pub(super) async fn position(app: &AppHandle) -> Result<Fix> {
        let options = PositionOptions {
            enable_high_accuracy: true,
            timeout: TIMEOUT_MS,
            maximum_age: MAX_AGE_MS,
        };
        let position = blocking(app, move |location| {
            location.get_current_position(Some(options))
        })
        .await?;

        Ok(Fix {
            latitude: position.coords.latitude,
            longitude: position.coords.longitude,
            accuracy: position.coords.accuracy,
        })
    }

    /// The plugin blocks its thread until the phone answers.
    async fn blocking<T: Send + 'static>(
        app: &AppHandle,
        ask: impl FnOnce(&Geolocation<tauri::Wry>) -> tauri_plugin_geolocation::Result<T>
        + Send
        + 'static,
    ) -> Result<T> {
        let app = app.clone();
        let answer = tauri::async_runtime::spawn_blocking(move || ask(app.geolocation()))
            .await
            .context("the location lookup stopped")?;

        answer
            .context("the phone gave no location")
            .map_err(DesktopError::from)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod platform {
    use super::{AppHandle, Fix, Result, refused};

    pub(super) async fn ask(_app: &AppHandle) -> Result<bool> {
        Err(refused("Only a phone can share its location."))
    }

    pub(super) async fn allowed(_app: &AppHandle) -> Result<bool> {
        Err(refused("Only a phone can share its location."))
    }

    pub(super) async fn position(_app: &AppHandle) -> Result<Fix> {
        Err(refused("Only a phone can share its location."))
    }
}
