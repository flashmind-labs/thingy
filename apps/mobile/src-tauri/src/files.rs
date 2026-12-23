//! Files the assistant sent in a chat: opened in another app or saved to
//! Downloads. The Android side is `android/FilesPlugin.kt`.

#![cfg_attr(not(mobile), allow(dead_code))]

use super::Phone;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State, Wry, plugin::TauriPlugin};
use thingy_proto::{ApiError, GetFile};
use tokio::{fs, io::AsyncWriteExt};
use uuid::Uuid;

/// What the app says for a file the server no longer has, as the desktop does.
const GONE: &str = "No longer available";
/// The folder of the app's cache that holds them.
const FOLDER: &str = "sent";
const UNKNOWN_TYPE: &str = "application/octet-stream";

/// Whether `id` names a file and nothing else, so it is safe in a path.
fn file_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// `name` as one part of a path, whatever the assistant called the file.
fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    let name = name.trim().trim_start_matches('.');

    if name.is_empty() {
        "file".into()
    } else {
        name.into()
    }
}

/// File `id` in `cache`, downloaded the first time it is asked for.
async fn cached(phone: &Phone, cache: &Path, id: &str, name: &str) -> anyhow::Result<PathBuf> {
    if !file_id(id) {
        anyhow::bail!("Bad file");
    }

    let folder = cache.join(FOLDER).join(id);
    let path = folder.join(file_name(name));

    if fs::try_exists(&path).await? {
        return Ok(path);
    }

    fs::create_dir_all(&folder).await?;
    // Named apart until it is whole; two taps do not share one.
    let part = folder.join(format!("{}.part", Uuid::new_v4()));
    let downloaded = download(phone, id, &part).await;

    if let Err(error) = downloaded {
        let _ = fs::remove_file(&part).await;
        return Err(error);
    }

    fs::rename(&part, &path).await?;
    Ok(path)
}

async fn download(phone: &Phone, id: &str, to: &Path) -> anyhow::Result<()> {
    let mut file = fs::File::create(to).await?;
    let mut offset = 0;

    loop {
        let request = GetFile {
            id: id.to_owned(),
            offset,
        };
        let part = phone.read(&request).await.map_err(gone)?;

        if part.data.is_empty() && offset < part.size {
            anyhow::bail!("The file did not arrive whole");
        }

        file.write_all(&part.data).await?;
        offset += u64::try_from(part.data.len())?;

        if offset >= part.size {
            file.flush().await?;
            return Ok(());
        }
    }
}

fn gone(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<ApiError>() {
        Some(ApiError::NotFound {}) => anyhow::anyhow!(GONE),
        _ => error,
    }
}

/// Opens file `id` in the app the phone has for it.
#[tauri::command]
pub(super) async fn open_file(
    app: AppHandle,
    phone: State<'_, Phone>,
    id: String,
    name: String,
    mime: Option<String>,
) -> tauri::Result<()> {
    hand_over(&app, &phone, "open", &id, &name, mime).await
}

/// Saves a copy of file `id` to Downloads.
#[tauri::command]
pub(super) async fn save_file(
    app: AppHandle,
    phone: State<'_, Phone>,
    id: String,
    name: String,
    mime: Option<String>,
) -> tauri::Result<()> {
    hand_over(&app, &phone, "save", &id, &name, mime).await
}

/// Puts the file in the cache and has the native side do `command` with it.
async fn hand_over(
    app: &AppHandle,
    phone: &Phone,
    command: &str,
    id: &str,
    name: &str,
    mime: Option<String>,
) -> tauri::Result<()> {
    let path = cached(phone, &app.path().app_cache_dir()?, id, name).await?;
    let mime = mime
        .filter(|mime| !mime.is_empty())
        .unwrap_or_else(|| UNKNOWN_TYPE.into());

    #[cfg(target_os = "android")]
    return Ok(app
        .state::<Native>()
        .0
        .run_mobile_plugin_async::<()>(
            command,
            serde_json::json!({ "path": path, "name": file_name(name), "mime": mime }),
        )
        .await
        .map_err(anyhow::Error::from)?);

    #[cfg(not(target_os = "android"))]
    {
        let _ = (command, path, mime);
        Err(anyhow::anyhow!("This phone cannot open or save it yet").into())
    }
}

#[cfg(target_os = "android")]
struct Native(tauri::plugin::PluginHandle<Wry>);

pub(super) fn init() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("sent-files")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Native(
                _api.register_android_plugin("app.thingy.mobile", "FilesPlugin")?,
            ));

            Ok(())
        })
        .build()
}

#[cfg(test)]
#[path = "tests/files.rs"]
mod tests;
