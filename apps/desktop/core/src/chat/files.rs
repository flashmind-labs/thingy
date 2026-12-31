//! Files and pictures sent in a chat: downloaded once into the cache, then
//! saved to Downloads or drawn as a data URL. The shell names the cache and
//! Downloads folders, and opens what these give it.

use crate::{
    error::{DesktopError, Result},
    thingy::Thingy,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs,
    path::{Path, PathBuf},
};
use thingy_proto::ApiError;
use uuid::Uuid;

/// What the bar shows for a file or picture the server no longer has.
pub const GONE: &str = "No longer available";

/// Whether `id` names a file and nothing else, so it is safe in a path.
fn file_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Downloads file `id` to `path` unless an earlier download left it there.
async fn cached(thingy: &Thingy, id: &str, path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }

    match thingy.download(id, path).await {
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(GONE.into())),
        other => other,
    }
}

/// File `id` in the app's cache folder `cache`, downloaded the first time it
/// is asked for.
pub async fn cached_file(
    thingy: &Thingy,
    cache: &Path,
    id: &str,
    name: &str,
    mime: Option<&str>,
) -> Result<PathBuf> {
    if !file_id(id) {
        return Err(DesktopError::BadRequest("bad file".into()));
    }

    let dir = cache.join("files").join(id);
    fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
    let path = dir.join(typed_name(name, mime));
    cached(thingy, id, &path).await?;
    Ok(path)
}

/// The bytes of file `id` in base64, as a message sends a file (`FileUpload`).
pub async fn file_data(
    thingy: &Thingy,
    cache: &Path,
    id: &str,
    name: &str,
    mime: Option<&str>,
) -> Result<String> {
    let path = cached_file(thingy, cache, id, name, mime).await?;
    let bytes = fs::read(&path).map_err(anyhow::Error::from)?;
    Ok(STANDARD.encode(bytes))
}

/// Saves a file Thingy sent to `downloads`, under a name not taken there
/// yet, and returns where it went.
pub async fn save_file(
    thingy: &Thingy,
    cache: &Path,
    downloads: &Path,
    id: &str,
    name: &str,
    mime: Option<&str>,
) -> Result<PathBuf> {
    let from = cached_file(thingy, cache, id, name, mime).await?;
    let to = free_name(downloads, &typed_name(name, mime));
    fs::copy(&from, &to).map_err(anyhow::Error::from)?;
    Ok(to)
}

/// Whether `path` is a file `save_file` put in `downloads`, so it is safe
/// to show.
pub fn saved_file(downloads: &Path, path: &Path) -> Result<()> {
    if path.parent() != Some(downloads) || !path.is_file() {
        return Err(DesktopError::BadRequest("not a saved file".into()));
    }

    Ok(())
}

/// `name` in `dir`, or the first of `name 2`, `name 3` and so on that is
/// free, the way Finder numbers a copy.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);

    if !path.exists() {
        return path;
    }

    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (2..1000)
        .map(|n| dir.join(format!("{stem} {n}{ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{stem} {}{ext}", Uuid::new_v4())))
}

/// A picture someone sent, as a data URL the bar can draw. Its bytes are
/// kept in the cache folder `cache`, so each one downloads once.
pub async fn picture(thingy: &Thingy, cache: &Path, id: &str, mime: &str) -> Result<String> {
    if !file_id(id) || !image_mime(mime) {
        return Err(DesktopError::BadRequest("bad picture".into()));
    }

    let dir = cache.join("pictures");
    fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
    let path = dir.join(id);
    cached(thingy, id, &path).await?;
    let bytes = fs::read(&path).map_err(anyhow::Error::from)?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Saves `data`, a file an email carries, to `downloads` as `name` under a
/// name not taken there yet, and returns where it went. It lands under a
/// `.part` name first, so a file cut off by a full disk is never opened.
pub fn save_download(
    downloads: &Path,
    name: &str,
    mime: Option<&str>,
    data: &[u8],
) -> Result<PathBuf> {
    let to = free_name(downloads, &typed_name(name, mime));
    let mut partial = to.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let written = fs::write(&partial, data).and_then(|()| fs::rename(&partial, &to));

    if let Err(error) = written {
        // Best effort: a leftover `.part` file is never opened.
        let _ = fs::remove_file(&partial);
        return Err(anyhow::Error::from(error).into());
    }

    Ok(to)
}

/// Saves a picture the bar holds as a data URL to `downloads`, as `name`
/// with the extension its type gives, and returns where it went.
pub fn save_picture(downloads: &Path, name: &str, url: &str) -> Result<PathBuf> {
    let (mime, data) = url
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
        .filter(|(mime, _)| image_mime(mime))
        .ok_or_else(|| DesktopError::BadRequest("bad picture".into()))?;
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| DesktopError::BadRequest("bad picture".into()))?;
    let to = free_name(downloads, &picture_name(name, mime));
    fs::write(&to, bytes).map_err(anyhow::Error::from)?;
    Ok(to)
}

/// Saves a text or code snippet to `downloads` as `name`, without overwriting an existing file.
pub fn save_text(downloads: &Path, name: &str, text: &str) -> Result<PathBuf> {
    let to = free_name(downloads, &file_name(name));
    fs::write(&to, text.as_bytes()).map_err(anyhow::Error::from)?;
    Ok(to)
}

/// `name` as a file name, with the extension of `mime` when it has none.
fn picture_name(name: &str, mime: &str) -> String {
    let name = file_name(name);

    if name.contains('.') {
        return name;
    }

    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/svg+xml" => "svg",
        other => other.trim_start_matches("image/"),
    };
    format!("{name}.{ext}")
}

/// Whether `mime` is a picture type plain enough to put in a data URL.
pub fn image_mime(mime: &str) -> bool {
    mime.strip_prefix("image/").is_some_and(|sub| {
        !sub.is_empty()
            && sub
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    })
}

/// `name` as a file name, with the extension `mime` takes when it has none,
/// so macOS opens it in the right app: a PDF named by an ID gets `.pdf`.
pub fn typed_name(name: &str, mime: Option<&str>) -> String {
    let name = file_name(name);
    let has_extension = name
        .rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && !ext.contains(' '));

    if has_extension {
        return name;
    }

    match mime.and_then(usual_extension) {
        Some(ext) => format!("{name}.{ext}"),
        None => name,
    }
}

/// The usual extension of `mime`: common types by name, as the type library
/// lists some in alphabetical order (plain text first as `asm`).
fn usual_extension(mime: &str) -> Option<&'static str> {
    let common = match mime {
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        "text/markdown" => "md",
        "text/calendar" => "ics",
        "application/json" => "json",
        "application/zip" => "zip",
        "application/msword" => "doc",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "video/mp4" => "mp4",
        "image/jpeg" => "jpg",
        _ => return mime_guess::get_mime_extensions_str(mime)?.first().copied(),
    };
    Some(common)
}

/// `name` without anything that would leave the file's folder.
pub fn file_name(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .trim_start_matches('.');
    if base.is_empty() {
        "file".into()
    } else {
        base.into()
    }
}

#[cfg(test)]
#[path = "../tests/chat_files.rs"]
mod tests;
