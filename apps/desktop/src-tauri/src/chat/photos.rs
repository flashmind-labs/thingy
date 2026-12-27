//! The phone's own pictures, for the grid that Photos opens in the message
//! box. The Android side is `PhotosPlugin.kt` in the phone app.

use crate::error::Result;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// A picture in the phone's library. The last one of a page asks for the next.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Photo {
    id: i64,
    /// Seconds since 1970.
    added: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "access", rename_all = "lowercase")]
pub(crate) enum Photos {
    /// Newest first. Only the shared ones when the user shares some.
    Allowed {
        photos: Vec<Photo>,
        more: bool,
    },
    None,
}

/// A page of the phone's pictures. Asks for access when the app has none.
#[tauri::command]
pub(crate) async fn phone_photos(app: AppHandle, after: Option<Photo>) -> Result<Photos> {
    platform::list(&app, after).await
}

/// Picture `id` as a JPEG data URI, at most `side` pixels on its longest side.
#[tauri::command]
pub(crate) async fn phone_photo(app: AppHandle, id: i64, side: u16) -> Result<String> {
    platform::read(&app, id, side.clamp(64, 4096)).await
}

#[cfg(target_os = "android")]
pub(crate) use platform::init;

#[cfg(target_os = "android")]
mod platform {
    use super::{Photo, Photos};
    use crate::error::Result;
    use anyhow::Context;
    use serde::Deserialize;
    use serde_json::json;
    use tauri::{
        AppHandle, Manager, Wry,
        plugin::{Builder, PluginHandle, TauriPlugin},
    };

    struct Native(PluginHandle<Wry>);

    #[derive(Deserialize)]
    struct Picture {
        url: String,
    }

    pub(crate) fn init() -> TauriPlugin<Wry> {
        Builder::new("photos")
            .setup(|app, api| {
                let native = api.register_android_plugin("app.thingy.mobile", "PhotosPlugin")?;
                app.manage(Native(native));

                Ok(())
            })
            .build()
    }

    pub(super) async fn list(app: &AppHandle, after: Option<Photo>) -> Result<Photos> {
        let photos = app
            .state::<Native>()
            .0
            .run_mobile_plugin_async("list", json!({ "after": after }))
            .await
            .context("the phone did not list its pictures")?;

        Ok(photos)
    }

    pub(super) async fn read(app: &AppHandle, id: i64, side: u16) -> Result<String> {
        let picture: Picture = app
            .state::<Native>()
            .0
            .run_mobile_plugin_async("read", json!({ "id": id, "side": side }))
            .await
            .context("the phone did not read the picture")?;

        Ok(picture.url)
    }
}

#[cfg(not(target_os = "android"))]
mod platform {
    use super::{Photo, Photos};
    use crate::error::{DesktopError, Result};
    use tauri::AppHandle;

    const ONLY_ANDROID: &str = "Only an Android phone lists its pictures.";

    pub(super) async fn list(_app: &AppHandle, _after: Option<Photo>) -> Result<Photos> {
        Err(DesktopError::BadRequest(ONLY_ANDROID.to_owned()))
    }

    pub(super) async fn read(_app: &AppHandle, _id: i64, _side: u16) -> Result<String> {
        Err(DesktopError::BadRequest(ONLY_ANDROID.to_owned()))
    }
}
