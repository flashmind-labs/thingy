//! One reachability check for every window. A dropped event stream prompts a
//! check, but only a failed health request puts the app into reconnect mode.

use super::Thingy;
use crate::error::{DesktopError, Result};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
use tauri::{AppHandle, Emitter, Manager, State};
use thingy_proto::Health;
use tokio::{sync::Notify, time::sleep};

const DEADLINE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(4);
/// The wait after a failed check while the user has just come back: the
/// phone's network may be a moment behind.
const RETURN_RETRY: Duration = Duration::from_millis(500);
/// Whether a failed check drops the connection, instead of leaving it to time
/// out. A Mac keeps its desktop link on the same endpoint, so it waits.
const REFRESH_WHEN_LOST: bool = cfg!(any(target_os = "android", target_os = "ios"));
const CHECK: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct Connection {
    disconnected: AtomicBool,
    retry: Notify,
    /// When the app went to the background, None while it is in front.
    left: Mutex<Option<SystemTime>>,
    /// The app is in front again after being in the background.
    returned: Notify,
}

#[tauri::command]
pub(crate) fn server_connection(connection: State<'_, Connection>, retry: bool) -> bool {
    if retry {
        connection.retry.notify_one();
    }

    connection.disconnected.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reachability {
    Inactive,
    Online,
    Offline,
}

impl From<Result<()>> for Reachability {
    fn from(result: Result<()>) -> Self {
        match result {
            Ok(()) | Err(DesktopError::Api(_)) => Self::Online,
            Err(DesktopError::Other(_) | DesktopError::BadRequest(_)) => Self::Offline,
            Err(DesktopError::NoServer | DesktopError::Unlinked | DesktopError::Revoked) => {
                Self::Inactive
            }
        }
    }
}

impl Connection {
    /// The app went to the background, where the system may freeze it.
    #[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
    pub(crate) fn suspended(&self) {
        *self.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(SystemTime::now());
    }

    /// The app is in front again. Its first start is not a return.
    #[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
    pub(crate) fn resumed(&self) {
        let left = self
            .left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();

        if let Some(left) = left {
            // The monotonic clock stops while a phone sleeps.
            let away = left.elapsed().unwrap_or_default();
            log::info!("back in front after {} s", away.as_secs());
            self.returned.notify_one();
        }
    }

    fn changed(&self, status: Reachability) -> bool {
        let offline = status == Reachability::Offline;
        self.disconnected.swap(offline, Ordering::Relaxed) != offline
    }

    fn update(&self, app: &AppHandle, thingy: &Arc<Thingy>, status: Reachability) {
        if !self.changed(status) {
            return;
        }

        let _ = app.emit("server-reconnecting", status == Reachability::Offline);

        if status == Reachability::Online {
            thingy.retry_events();
            let _ = app.emit("reconnected", ());
            let synced = Arc::clone(thingy);
            tauri::async_runtime::spawn(async move {
                synced.sync_system_timezone().await;
            });
        }
    }
}

pub(crate) async fn watch(app: AppHandle, thingy: Arc<Thingy>) {
    let connection = app.state::<Connection>();

    loop {
        thingy.until_linked().await;
        thingy.sync_system_timezone().await;

        tokio::select! {
            () = thingy.until_unlinked() => {}
            () = thingy.until_replaced() => {}
            () = monitor(&app, &thingy, &connection) => {}
        }

        connection.update(&app, &thingy, Reachability::Inactive);
    }
}

async fn monitor(app: &AppHandle, thingy: &Arc<Thingy>, connection: &Connection) {
    // Set from a return until the server answers.
    let mut returned: Option<Instant> = None;

    loop {
        let probe = tokio::select! {
            // A check cut off by the background says nothing about now.
            () = connection.returned.notified() => {
                returned = Some(Instant::now());
                refresh(thingy).await;
                continue;
            }
            probe = thingy.call_within(Health {}, DEADLINE) => probe,
        };
        let status = Reachability::from(probe);

        if !thingy.linked() || status == Reachability::Inactive {
            return;
        }

        connection.update(app, thingy, status);

        // A phone changes networks and is frozen often, which can leave a
        // dead connection that looks open.
        if REFRESH_WHEN_LOST && status == Reachability::Offline {
            refresh(thingy).await;
        }

        if status == Reachability::Online
            && let Some(at) = returned.take()
        {
            log::info!("connected {} ms after the return", at.elapsed().as_millis());
        }

        let delay = if status == Reachability::Offline && returned.is_some() {
            RETURN_RETRY
        } else if status == Reachability::Offline {
            RETRY
        } else {
            CHECK
        };

        tokio::select! {
            () = connection.retry.notified() => {}
            () = connection.returned.notified() => {
                returned = Some(Instant::now());
                refresh(thingy).await;
            }
            () = sleep(delay) => {}
            () = stream_changed(thingy) => {}
        }
    }
}

/// Drops a connection that died in the background, so the next check dials.
async fn refresh(thingy: &Thingy) {
    match thingy.refresh_connection().await {
        Ok(dropped) => log::info!("the old connection was dropped: {dropped}"),
        Err(e) => log::info!("readying the connection: {e}"),
    }
}

// Read the local stream flag between probes without sending more requests.
async fn stream_changed(thingy: &Thingy) {
    let open = thingy.events_open();
    while thingy.events_open() == open {
        sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(test)]
#[path = "../tests/thingy_connection.rs"]
mod tests;
