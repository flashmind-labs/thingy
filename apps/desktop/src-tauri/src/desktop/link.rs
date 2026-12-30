//! Keeping the desktop link up: the app dials its server with
//! `DESKTOP_ALPN` from the endpoint and key its requests use, serves every
//! stream the server opens on it, and dials again with a growing pause when
//! the connection drops or another assistant replaces the server. Only a
//! linked app with an iroh server has a link.

use super::{Desktop, serve};
use crate::thingy::Thingy;
use iroh::endpoint::{Connection, VarInt};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use thingy_proto::desktop::{Access, LocalMcpServer, Push, write_frame};
use tokio::{sync::watch as channel, time::sleep};

/// The first and longest pause before dialing again.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LAST_PAUSE: Duration = Duration::from_secs(60);
/// A connection that stayed up this long starts the pauses over.
const STEADY: Duration = Duration::from_secs(30);
/// Why the app closes its link: it was signed out or is quitting.
const CLOSED: u32 = 0;

/// The task that keeps the link up while the user lets the assistant run
/// commands or see the screen. Turning both off or quitting stops the task,
/// which closes the connection and ends its sessions.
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

    /// Uses `access`: dials the link while it allows anything or has local
    /// MCP servers, and closes it once neither is active. The server hears
    /// each change at once.
    pub(crate) fn set_access(&self, access: Access) {
        self.desktop.set_access(access);
        self.sync();

        // Only seeing and using the screen needs Accessibility and Screen
        // Recording: the first time it is on in a launch, they are asked for.
        if access.screen {
            let desktop = self.desktop.clone();
            tauri::async_runtime::spawn_blocking(move || desktop.ask_access());
        }
    }

    /// Starts or stops the link based on whether Mac access or local MCP
    /// servers need it.
    pub(crate) fn sync(&self) {
        let needed = *self.desktop.access().borrow()
            != Access {
                commands: false,
                screen: false,
            }
            || self.desktop.local_mcp().has_pushed();

        if needed {
            self.start();
        } else {
            self.stop();
        }
    }

    /// Dials the link, unless it is up already.
    fn start(&self) {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);

        if task.is_some() {
            return;
        }

        let follow = follow(self.thingy.clone(), self.desktop.clone());
        *task = Some(tauri::async_runtime::spawn(follow));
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
            () = push_access(&connection, desktop.access()) => {}
            () = push_local_mcp(&connection, desktop.local_mcp().subscribe_pushed()) => {}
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

/// Tells the server what the user lets the assistant do here: at once, so
/// it hears before a turn starts, and again on each change. Each goes out
/// alone on a stream of its own. Never returns.
async fn push_access(connection: &Connection, mut access: channel::Receiver<Access>) {
    loop {
        let now = *access.borrow_and_update();

        if let Err(e) = push_one(connection, now).await {
            log::info!("telling the server what this Mac allows: {e}");
        }

        if access.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

async fn push_one(connection: &Connection, access: Access) -> anyhow::Result<()> {
    let mut send = connection.open_uni().await?;
    write_frame(&mut send, &Push::Access(access)).await?;
    send.finish()?;
    Ok(())
}

/// Pushes local MCP server schemas and permissions to the server on connect
/// and whenever they change.
async fn push_local_mcp(
    connection: &Connection,
    mut servers: channel::Receiver<Vec<LocalMcpServer>>,
) {
    loop {
        let now = servers.borrow_and_update().clone();

        if let Err(e) = push_local_one(connection, now).await {
            log::info!("telling the server about local MCP servers: {e}");
        }

        if servers.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

async fn push_local_one(
    connection: &Connection,
    servers: Vec<LocalMcpServer>,
) -> anyhow::Result<()> {
    let mut send = connection.open_uni().await?;
    write_frame(&mut send, &Push::LocalMcp(servers)).await?;
    send.finish()?;
    Ok(())
}
