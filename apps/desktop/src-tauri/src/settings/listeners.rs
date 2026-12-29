//! Event listeners in Settings: connections the server keeps open to outside event streams.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::Service,
};
use thingy_proto::{
    ApiError, CreateListener, DeleteListener, ListListeners, ListenerInfo, ListenerRules,
    ListenerSource, ListenerStarts, UpdateListener,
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
) -> Result<ListenerInfo> {
    let request = CreateListener {
        name,
        source,
        rules,
        starts,
    };
    plain(thingy.call(request).await)
}

/// Changes a listener; `None` keeps that part.
#[tauri::command]
pub async fn update_listener(
    thingy: Service<'_>,
    id: String,
    name: Option<String>,
    source: Option<ListenerSource>,
    rules: Option<ListenerRules>,
    starts: Option<ListenerStarts>,
    enabled: Option<bool>,
) -> Result<ListenerInfo> {
    let request = UpdateListener {
        id,
        name,
        source,
        rules,
        starts,
        enabled,
    };
    plain(thingy.call(request).await)
}

#[tauri::command]
pub async fn delete_listener(thingy: Service<'_>, id: String) -> Result<()> {
    plain(thingy.call(DeleteListener { id }).await)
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
