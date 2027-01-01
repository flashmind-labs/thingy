//! Files and pictures sent in a chat, as commands over the core's cache
//! (`thingy_desktop_core::chat::files`): opened, saved to Downloads or
//! drawn as a data URL.

use super::clipboard::ImageClipboard;
use crate::{
    bar::app::open,
    error::{CommandError, Result},
    thingy::Service,
};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager, State};
use thingy_desktop_core::chat::files;

/// Opens a file Thingy sent, downloading it into the cache the first time.
#[tauri::command]
pub async fn open_file(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    name: String,
    mime: Option<String>,
) -> Result<(), CommandError> {
    let cache = app.path().app_cache_dir()?;
    Ok(open(
        files::cached_file(&thingy, &cache, &id, &name, mime.as_deref()).await?,
    )?)
}

/// The bytes of a file a message carried, in base64, to send it again with
/// the message once that is edited.
#[tauri::command]
pub async fn file_data(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    name: String,
    mime: Option<String>,
) -> Result<String, CommandError> {
    let cache = app.path().app_cache_dir()?;
    Ok(files::file_data(&thingy, &cache, &id, &name, mime.as_deref()).await?)
}

/// Saves a file Thingy sent to Downloads, under a name not taken there yet,
/// and returns where it went.
#[tauri::command]
pub async fn save_file(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    name: String,
    mime: Option<String>,
) -> Result<PathBuf, CommandError> {
    let cache = app.path().app_cache_dir()?;
    let downloads = app.path().download_dir()?;
    Ok(files::save_file(&thingy, &cache, &downloads, &id, &name, mime.as_deref()).await?)
}

/// Shows a file `save_file` put in Downloads in Finder.
#[tauri::command]
pub fn reveal_file(app: AppHandle, path: PathBuf) -> Result<(), CommandError> {
    files::saved_file(&app.path().download_dir()?, &path)?;
    crate::platform::reveal(&path)?;
    Ok(())
}

/// A picture someone sent, as a data URL the bar can draw. Its bytes are
/// kept in the cache, so each one downloads once.
#[tauri::command]
pub async fn picture(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    mime: String,
) -> Result<String, CommandError> {
    let cache = app.path().app_cache_dir()?;
    Ok(files::picture(&thingy, &cache, &id, &mime).await?)
}

/// A compact JPEG thumbnail data URL for a cached chat picture.
#[tauri::command]
pub async fn picture_thumb(
    app: AppHandle,
    thingy: Service<'_>,
    id: String,
    mime: String,
) -> Result<String, CommandError> {
    let cache = app.path().app_cache_dir()?;
    Ok(files::picture_thumb(&thingy, &cache, &id, &mime).await?)
}

/// Saves a picture the bar holds as a data URL to Downloads, as `name`
/// with the extension its type gives, and returns where it went.
#[tauri::command]
pub fn save_picture(app: AppHandle, name: String, url: String) -> Result<PathBuf, CommandError> {
    Ok(files::save_picture(
        &app.path().download_dir()?,
        &name,
        &url,
    )?)
}

/// Saves a code or text snippet to Downloads as `name`, returning its saved path.
#[tauri::command]
pub fn save_text(app: AppHandle, name: String, text: String) -> Result<PathBuf, CommandError> {
    Ok(files::save_text(&app.path().download_dir()?, &name, &text)?)
}

/// Packages chat files or pictures into a `.zip` archive in Downloads and returns its saved path.
#[tauri::command]
pub async fn save_files_zip(
    app: AppHandle,
    thingy: Service<'_>,
    name: String,
    files: Vec<files::ZipSourceFile>,
) -> Result<PathBuf, CommandError> {
    let cache = app.path().app_cache_dir()?;
    let downloads = app.path().download_dir()?;
    Ok(files::save_files_zip(&thingy, &cache, &downloads, &name, &files).await?)
}

/// Copies the renderer's PNG through the native clipboard, without webview permissions.
#[tauri::command]
pub async fn copy_diagram_image(
    clipboard: State<'_, Arc<ImageClipboard>>,
    png: String,
) -> Result<()> {
    let clipboard = clipboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || clipboard.copy_png(&png))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(())
}
