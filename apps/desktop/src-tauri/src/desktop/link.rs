//! Keeping the desktop link up: the app dials its server with
//! `DESKTOP_ALPN` from the endpoint and key its requests use, serves every
//! stream the server opens on it, and dials again with a growing pause when
//! the connection drops or another assistant replaces the server. Only a
//! linked app with an iroh server has a link.

use super::session::{Desktop, Ending};
use crate::thingy::Thingy;
use iroh::endpoint::{Connection, VarInt};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use tokio::{task::JoinSet, time::sleep};

/// The first and longest pause before dialing again.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LAST_PAUSE: Duration = Duration::from_secs(60);
/// A connection that stayed up this long starts the pauses over.
const STEADY: Duration = Duration::from_secs(30);
/// Why the app closes its link: it was signed out or is quitting.
const CLOSED: u32 = 0;

/// The task that keeps the link up while "Let Thingy use this Mac" is on.
/// Turning it off or quitting stops the task, which closes the connection
/// and ends its sessions.
pub(crate) struct DesktopLink {
    thingy: Arc<Thingy>,
    desktop: Arc<Desktop>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopLink {
    /// A link that does not dial until `start`.
    pub(crate) fn new(thingy: Arc<Thingy>, desktop: Arc<Desktop>) -> Self {
        Self {
            thingy,
            desktop,
            task: Mutex::new(None),
        }
    }

    /// Dials the link, unless it is up already.
    pub(crate) fn start(&self) {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);

        if task.is_some() {
            return;
        }

        let follow = follow(self.thingy.clone(), self.desktop.clone());
        *task = Some(tauri::async_runtime::spawn(follow));
        // The first start of a launch asks for the permissions it lacks.
        let desktop = self.desktop.clone();
        tauri::async_runtime::spawn_blocking(move || desktop.ask_access());
    }

    /// Closes the link and hides the overlay of any session it served.
    pub(crate) fn stop(&self) {
        let task = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();

        if let Some(task) = task {
            task.abort();
            self.desktop.stop();
        }
    }
}

/// Dials, serves and dials again, for as long as the app runs.
async fn follow(thingy: Arc<Thingy>, desktop: Arc<Desktop>) {
    let mut pause = FIRST_PAUSE;

    loop {
        let connection = match thingy.desktop_link().await {
            Ok(Some(connection)) => connection,
            Ok(None) => {
                // No server yet, or one reached by URL: wait for another.
                log::info!("no server over iroh, so no desktop link for now");
                thingy.until_replaced().await;
                continue;
            }
            Err(e) => {
                log::debug!("dialing the desktop link: {e}");
                sleep(pause).await;
                pause = (pause * 2).min(LAST_PAUSE);
                continue;
            }
        };
        let up = tokio::time::Instant::now();

        tokio::select! {
            ended = serve(&connection, desktop.clone()) => {
                log::info!("the desktop link closed: {ended}");
            }
            () = super::watch::push(&connection, desktop.live(), desktop.held()) => {}
            () = thingy.until_unlinked() => {
                connection.close(VarInt::from_u32(CLOSED), b"signed out");
            }
            () = thingy.until_replaced() => {
                connection.close(VarInt::from_u32(CLOSED), b"another assistant");
                pause = FIRST_PAUSE;
                continue;
            }
        }

        if up.elapsed() >= STEADY {
            pause = FIRST_PAUSE;
        }

        sleep(pause).await;
        pause = (pause * 2).min(LAST_PAUSE);
    }
}

/// Serves each stream the server opens on `connection` as a session, until
/// the connection closes. Sessions still running then end with it.
pub(crate) async fn serve(connection: &Connection, desktop: Arc<Desktop>) -> String {
    let mut sessions = JoinSet::new();

    loop {
        tokio::select! {
            accepted = connection.accept_bi() => {
                let (mut send, recv) = match accepted {
                    Ok(stream) => stream,
                    Err(e) => return e.to_string(),
                };
                let desktop = desktop.clone();
                sessions.spawn(async move {
                    match desktop.serve(&mut send, recv).await {
                        Ok(Ending::Finished | Ending::Stopped) => {
                            if let Err(e) = send.finish() {
                                log::debug!("finishing a desktop session: {e}");
                            }
                        }
                        Err(e) => log::warn!("a desktop session failed: {e:#}"),
                    }
                });
            }
            Some(done) = sessions.join_next() => {
                if let Err(e) = done {
                    log::warn!("a desktop session panicked: {e}");
                }
            }
        }
    }
}
