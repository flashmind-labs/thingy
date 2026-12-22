//! One reachability check for every window. A dropped event stream prompts a
//! check, but only a failed health request puts the app into reconnect mode.

use super::Thingy;
use crate::error::{DesktopError, Result};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
use thingy_proto::Health;
use tokio::{sync::Notify, time::sleep};

const DEADLINE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(4);
const CHECK: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct Connection {
    disconnected: AtomicBool,
    retry: Notify,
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
    loop {
        let status = Reachability::from(thingy.call_within(Health {}, DEADLINE).await);

        if !thingy.linked() || status == Reachability::Inactive {
            return;
        }

        connection.update(app, thingy, status);
        let delay = if status == Reachability::Offline {
            RETRY
        } else {
            CHECK
        };

        tokio::select! {
            () = connection.retry.notified() => {}
            () = sleep(delay) => {}
            () = stream_changed(thingy) => {}
        }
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
