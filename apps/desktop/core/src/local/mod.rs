//! The Thingy server on this Mac, for "Run on this Mac": the `thingy-server`
//! the app carries and its own Postgres, started and stopped by the app,
//! with their files in its data folder. The app dials it over iroh at a
//! direct address, the way it reaches a hosted one, and owns it: the config
//! names this app's key as its only owner.

mod bundle;
mod files;
pub mod keychain;
mod postgres;
mod server;

pub use bundle::Bundle;
pub use files::LocalFiles;

use crate::events::{CoreEvent, Events};
use anyhow::Result;
use iroh::EndpointId;
use postgres::Postgres;
use secrecy::SecretString;
use serde::Serialize;
use server::ServerProcess;
use std::{future::Future, path::Path};
use tokio::sync::{Mutex, watch};

/// Lines of the server's output a failure shows.
const TAIL_LINES: usize = 20;

/// Where the local server stands, as Settings shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum LocalStatus {
    /// This build carries no local server.
    Missing,
    Stopped,
    /// It cannot start without a model key.
    NeedsKey,
    Starting {
        step: StartStep,
    },
    Running,
    /// It did not start, or stopped by itself: why, and the end of its output.
    Failed {
        message: String,
        log: Vec<String>,
    },
}

/// The keys a start hands the server: the model key, and the optional keys
/// of the features that call other services, each None when not saved.
#[derive(Clone)]
pub struct LocalKeys {
    pub provider: SecretString,
    /// Connected apps.
    pub composio: Option<SecretString>,
    /// Web search and reading pages.
    pub firecrawl: Option<SecretString>,
    /// Live voice's hearing and speech.
    pub elevenlabs: Option<SecretString>,
}

impl LocalKeys {
    /// Just the model key.
    pub fn new(provider: SecretString) -> Self {
        Self {
            provider,
            composio: None,
            firecrawl: None,
            elevenlabs: None,
        }
    }
}

/// What a start is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartStep {
    Database,
    Server,
}

/// The local server, made once at launch. Nothing runs until `start`.
pub struct LocalServer {
    files: LocalFiles,
    bundle: Option<Bundle>,
    /// This app's key, the server's owner.
    owner: EndpointId,
    status: watch::Sender<LocalStatus>,
    events: Events,
    running: Mutex<Option<Running>>,
}

struct Running {
    postgres: Postgres,
    server: ServerProcess,
}

impl LocalServer {
    pub fn new(data_dir: &Path, bundle: Option<Bundle>, owner: EndpointId, events: Events) -> Self {
        let status = if bundle.is_some() {
            LocalStatus::Stopped
        } else {
            LocalStatus::Missing
        };

        Self {
            files: LocalFiles::new(data_dir),
            bundle,
            owner,
            status: watch::Sender::new(status),
            events,
            running: Mutex::new(None),
        }
    }

    /// Whether this build carries the local server.
    pub fn available(&self) -> bool {
        self.bundle.is_some()
    }

    pub fn status(&self) -> LocalStatus {
        self.status.borrow().clone()
    }

    /// The address the app dials for it, None in a build without it.
    pub fn address(&self) -> Option<String> {
        self.bundle.as_ref()?;

        match self.files.address() {
            Ok(address) => Some(address),
            Err(e) => {
                log::warn!("the local server's address: {e:#}");
                None
            }
        }
    }

    /// Starts Postgres and the server, after stopping what runs, then waits
    /// for `ready`, given the address to dial, while the server runs.
    /// Running once `ready` succeeds; the config with the keys is removed
    /// then. Failed with the server's last lines otherwise.
    pub async fn start<T, F>(&self, keys: &LocalKeys, ready: impl FnOnce(String) -> F) -> Result<T>
    where
        F: Future<Output = Result<T>>,
    {
        let mut running = self.running.lock().await;
        self.stop_running(&mut running).await;
        let Some(bundle) = &self.bundle else {
            anyhow::bail!("this build of Thingy has no local server");
        };

        self.set(LocalStatus::Starting {
            step: StartStep::Database,
        });
        let started = self.start_processes(bundle, keys).await;
        let (started, address) = match started {
            Ok(started) => started,
            Err(e) => {
                self.files.remove_config();
                self.fail(&e, Vec::new());
                return Err(e);
            }
        };

        let answered = tokio::select! {
            answered = ready(address) => answered,
            status = started.server.ended() => Err(anyhow::anyhow!("the local server stopped ({status})")),
        };
        self.files.remove_config();

        match answered {
            Ok(value) => {
                self.set(LocalStatus::Running);
                self.watch_exit(&started);
                *running = Some(started);
                Ok(value)
            }
            Err(e) => {
                self.fail(&e, started.server.output.tail(TAIL_LINES));
                started.server.stop(&self.files).await;

                if let Err(e) = started.postgres.stop().await {
                    log::warn!("{e:#}");
                }

                Err(e)
            }
        }
    }

    async fn start_processes(
        &self,
        bundle: &Bundle,
        keys: &LocalKeys,
    ) -> Result<(Running, String)> {
        // First, so its port is free again and the address stays the same.
        server::stop_left(&self.files.server_pid()).await;
        let (iroh_port, db_password) = self.files.port_and_password()?;
        let id = self.files.server_id()?;
        let postgres = Postgres::start(bundle, &self.files, &db_password).await?;
        self.set(LocalStatus::Starting {
            step: StartStep::Server,
        });

        let config = self.files.write_config(&files::ConfigSettings {
            iroh_port,
            db_port: postgres.port,
            db_password: &db_password,
            keys,
            owner: self.owner,
        });
        let server = match config {
            Ok(config) => ServerProcess::spawn(bundle, &self.files, &config).await,
            Err(e) => Err(e),
        };

        match server {
            Ok(server) => Ok((Running { postgres, server }, files::address(id, iroh_port))),
            Err(e) => {
                if let Err(e) = postgres.stop().await {
                    log::warn!("{e:#}");
                }

                Err(e)
            }
        }
    }

    /// Marks the server failed when it ends by itself.
    fn watch_exit(&self, running: &Running) {
        let ended = running.server.clone_exit();
        let output = running.server.output.clone();
        let status = self.status.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let code = ended.await;

            if *status.borrow() != LocalStatus::Running {
                return;
            }

            let log = output.tail(TAIL_LINES);
            log::warn!(
                "the local server stopped ({code}); its last lines:\n{}",
                log.join("\n")
            );
            let failed = LocalStatus::Failed {
                message: format!("The local server stopped ({code})."),
                log,
            };
            status.send_replace(failed.clone());
            events.send(CoreEvent::LocalServer(failed));
        });
    }

    /// Notes that it cannot start until the user gives a model key.
    pub fn needs_key(&self) {
        if self.bundle.is_some() {
            self.set(LocalStatus::NeedsKey);
        }
    }

    /// Stops the server, then Postgres.
    pub async fn stop(&self) {
        let mut running = self.running.lock().await;
        self.stop_running(&mut running).await;
    }

    async fn stop_running(&self, running: &mut Option<Running>) {
        if let Some(running) = running.take() {
            // Stopped on purpose: what watches for an exit says nothing.
            self.set(LocalStatus::Stopped);
            running.server.stop(&self.files).await;

            if let Err(e) = running.postgres.stop().await {
                log::warn!("{e:#}");
            }
        }

        if self.bundle.is_some() {
            self.set(LocalStatus::Stopped);
        }
    }

    fn fail(&self, e: &anyhow::Error, log: Vec<String>) {
        log::warn!(
            "the local server did not start: {e:#}; its last lines:\n{}",
            log.join("\n")
        );
        self.set(LocalStatus::Failed {
            message: format!("{e:#}"),
            log,
        });
    }

    fn set(&self, status: LocalStatus) {
        if self.status.send_if_modified(|now| {
            let changed = *now != status;
            *now = status.clone();
            changed
        }) {
            self.events.send(CoreEvent::LocalServer(status));
        }
    }
}

#[cfg(test)]
#[path = "../tests/local.rs"]
mod tests;
