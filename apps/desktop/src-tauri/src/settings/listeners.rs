//! Event listeners in Settings: connections the server keeps open to outside event streams.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{State, async_runtime::JoinHandle, ipc::Channel};
use thingy_proto::{
    ApiError, CreateListener, DeleteListener, ListListeners, ListenerInfo, ListenerPreview,
    ListenerRules, ListenerSource, ListenerStarts, PreviewListener, UpdateListener,
};

/// The user's listeners; `None` on servers from before them.
#[tauri::command]
pub async fn list_listeners(thingy: Service<'_>) -> Result<Option<Vec<ListenerInfo>>> {
    match thingy.call(ListListeners {}).await {
        Ok(listeners) => Ok(Some(listeners)),
        Err(e) if unknown_op(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn create_listener(
    thingy: Service<'_>,
    name: String,
    source: ListenerSource,
    rules: ListenerRules,
    starts: ListenerStarts,
    wakes_per_hour: Option<u32>,
) -> Result<ListenerInfo> {
    let request = CreateListener {
        name,
        source,
        rules,
        starts,
        wakes_per_hour,
    };
    plain(thingy.call(request).await)
}

/// Changes a listener; `None` keeps that part.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn update_listener(
    thingy: Service<'_>,
    id: String,
    name: Option<String>,
    source: Option<ListenerSource>,
    rules: Option<ListenerRules>,
    starts: Option<ListenerStarts>,
    enabled: Option<bool>,
    wakes_per_hour: Option<u32>,
) -> Result<ListenerInfo> {
    let request = UpdateListener {
        id,
        name,
        source,
        rules,
        starts,
        enabled,
        wakes_per_hour,
    };
    plain(thingy.call(request).await)
}

#[tauri::command]
pub async fn delete_listener(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteListener { id }).await)
}

/// The look at a source that Settings has open, at most one.
#[derive(Default)]
pub struct ListenerLook(Mutex<Option<JoinHandle<()>>>);

impl ListenerLook {
    fn task(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows what `source` says into `on_event`, in place of an earlier look.
#[tauri::command]
pub fn preview_listener(
    thingy: Service<'_>,
    look: State<'_, ListenerLook>,
    source: ListenerSource,
    on_event: Channel<ListenerPreview>,
) {
    let thingy = thingy.inner().clone();
    let mut task = look.task();

    if let Some(old) = task.take() {
        old.abort();
    }

    *task = Some(tauri::async_runtime::spawn(async move {
        let shown = async {
            let mut events = thingy.stream(PreviewListener { source }).await?;

            while let Some(event) = events.next().await? {
                if on_event.send(event).is_err() {
                    break;
                }
            }

            Ok(())
        };

        if let Err(error) = plain::<()>(shown.await) {
            // A window that closed hears nothing more.
            let _ = on_event.send(ListenerPreview::Ended {
                why: error.to_string(),
            });
        }
    }));
}

/// Ends the look at a source, which closes its connection.
#[tauri::command]
pub fn stop_listener_preview(look: State<'_, ListenerLook>) {
    if let Some(task) = look.task().take() {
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
