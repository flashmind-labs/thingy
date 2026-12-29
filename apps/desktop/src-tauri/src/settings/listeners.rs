//! Event listeners in Settings, which shows them: connections the server keeps open to outside event streams.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{State, async_runtime::JoinHandle, ipc::Channel};
use thingy_proto::{ApiError, ListListeners, ListenerInfo, ListenerWatch, WatchListener};

/// The user's listeners; `None` on servers from before them.
#[tauri::command]
pub async fn list_listeners(thingy: Service<'_>) -> Result<Option<Vec<ListenerInfo>>> {
    match thingy.call(ListListeners {}).await {
        Ok(listeners) => Ok(Some(listeners)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The listener's stream that Settings shows, at most one.
#[derive(Default)]
pub struct WatchedStream(Mutex<Option<JoinHandle<()>>>);

impl WatchedStream {
    fn task(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows what the stream of listener `id` says into `on_event`, in place of an earlier one.
#[tauri::command]
pub fn watch_listener(
    thingy: Service<'_>,
    watched: State<'_, WatchedStream>,
    id: String,
    on_event: Channel<ListenerWatch>,
) {
    let thingy = thingy.inner().clone();
    let mut task = watched.task();

    if let Some(old) = task.take() {
        old.abort();
    }

    *task = Some(tauri::async_runtime::spawn(async move {
        let shown = async {
            let mut events = thingy.stream(WatchListener { id }).await?;

            while let Some(event) = events.next().await? {
                if on_event.send(event).is_err() {
                    break;
                }
            }

            Ok(())
        };

        if let Err(error) = plain::<()>(shown.await) {
            // A window that closed hears nothing more.
            let _ = on_event.send(ListenerWatch::Ended {
                why: error.to_string(),
            });
        }
    }));
}

/// Stops showing a listener's stream, which closes its connection.
#[tauri::command]
pub fn stop_watching_listener(watched: State<'_, WatchedStream>) {
    if let Some(task) = watched.task().take() {
        task.abort();
    }
}

fn plain<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(DesktopError::Api(ApiError::BadRequest { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "That listener is gone. It may have been deleted elsewhere.".into(),
        )),
        answer => answer,
    }
}
