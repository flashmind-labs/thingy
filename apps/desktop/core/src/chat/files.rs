//! Files and pictures sent in a chat: downloaded once into the cache, then
//! saved to Downloads or drawn as a data URL. The shell names the cache and
//! Downloads folders, and opens what these give it.

use crate::{
    error::{DesktopError, Result},
    thingy::Thingy,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage, codecs::jpeg::JpegEncoder,
    imageops::FilterType, metadata::Orientation,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};
use thingy_proto::ApiError;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

/// What the bar shows for a file or picture the server no longer has.
pub const GONE: &str = "No longer available";

type DownloadGates = Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>;

static IN_FLIGHT_DOWNLOADS: OnceLock<DownloadGates> = OnceLock::new();

fn download_gate(path: &Path) -> Arc<AsyncMutex<()>> {
    let gates = IN_FLIGHT_DOWNLOADS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = gates.lock().unwrap_or_else(PoisonError::into_inner);
    map.entry(path.to_path_buf())
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn release_download_gate(path: &Path, gate: &Arc<AsyncMutex<()>>) {
    let Some(gates) = IN_FLIGHT_DOWNLOADS.get() else {
        return;
    };
    let mut map = gates.lock().unwrap_or_else(PoisonError::into_inner);

    // One reference in `map` and one in the caller means no other task is waiting.
    if Arc::strong_count(gate) <= 2 {
        map.remove(path);
    }
}

/// Whether `id` names a file and nothing else, so it is safe in a path.
fn file_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Downloads file `id` to `path` unless an earlier download left it there.
/// Concurrent callers for the same `path` share one download.
async fn cached(thingy: &Thingy, id: &str, path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }

    let gate = download_gate(path);
    let result = {
        let _guard = gate.lock().await;
        if path.exists() {
            Ok(())
        } else {
            match thingy.download(id, path).await {
                Err(DesktopError::Api(ApiError::NotFound {})) => {
                    Err(DesktopError::BadRequest(GONE.into()))
                }
                other => other,
            }
        }
    };
    release_download_gate(path, &gate);
    result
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

const THUMB_MAX_SIDE_PX: u32 = 480;
const THUMB_PASSTHROUGH_MAX_BYTES: u64 = 120_000;
const THUMB_FALLBACK_MAX_BYTES: u64 = 2_000_000;
const THUMB_JPEG_QUALITY: u8 = 82;

/// A compact thumbnail data URL for a cached chat picture. Thumbnails fit
/// within 480x480 and live under `picture-thumbs` on disk.
pub async fn picture_thumb(thingy: &Thingy, cache: &Path, id: &str, mime: &str) -> Result<String> {
    if !file_id(id) || !image_mime(mime) {
        return Err(DesktopError::BadRequest("bad picture".into()));
    }

    let thumbs_dir = cache.join("picture-thumbs");
    let thumb_path = thumbs_dir.join(format!("{id}.jpg"));
    if let Ok(bytes) = fs::read(&thumb_path)
        && !bytes.is_empty()
    {
        return Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)));
    }

    let pictures_dir = cache.join("pictures");
    let path = pictures_dir.join(id);
    if !path.exists() {
        let gate = download_gate(&thumb_path);
        let remote_result = {
            let _guard = gate.lock().await;
            if let Ok(bytes) = fs::read(&thumb_path)
                && !bytes.is_empty()
            {
                Some(Ok(format!(
                    "data:image/jpeg;base64,{}",
                    STANDARD.encode(bytes)
                )))
            } else if path.exists() {
                None
            } else {
                match thingy.picture_thumb(id).await {
                    Ok(thumb) if !thumb.data.is_empty() && image_mime(&thumb.mime) => {
                        if thumb.mime == "image/jpeg" {
                            let _ = write_atomic_thumb(&thumbs_dir, &thumb_path, id, &thumb.data);
                        }
                        Some(Ok(format!(
                            "data:{};base64,{}",
                            thumb.mime,
                            STANDARD.encode(&thumb.data)
                        )))
                    }
                    Err(DesktopError::Api(ApiError::NotFound {})) => {
                        Some(Err(DesktopError::BadRequest(GONE.into())))
                    }
                    Ok(_) | Err(_) => None,
                }
            }
        };
        release_download_gate(&thumb_path, &gate);

        if let Some(done) = remote_result {
            return done;
        }
    }

    fs::create_dir_all(&pictures_dir).map_err(anyhow::Error::from)?;
    cached(thingy, id, &path).await?;

    let id = id.to_owned();
    let mime = mime.to_owned();
    tokio::task::spawn_blocking(move || {
        build_picture_thumb(&path, &thumbs_dir, &thumb_path, &id, &mime)
    })
    .await
    .map_err(anyhow::Error::from)?
}

fn build_picture_thumb(
    path: &Path,
    thumbs_dir: &Path,
    thumb_path: &Path,
    id: &str,
    mime: &str,
) -> Result<String> {
    if let Ok(bytes) = fs::read(thumb_path)
        && !bytes.is_empty()
    {
        return Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)));
    }

    let file_len = fs::metadata(path).map_err(anyhow::Error::from)?.len();
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(anyhow::Error::from)?;

    let mut decoder = match reader.into_decoder() {
        Ok(decoder) => decoder,
        Err(_) => return fallback_small_original(path, mime, file_len),
    };

    let (width, height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    if width <= THUMB_MAX_SIDE_PX
        && height <= THUMB_MAX_SIDE_PX
        && file_len <= THUMB_PASSTHROUGH_MAX_BYTES
        && orientation == Orientation::NoTransforms
    {
        let bytes = fs::read(path).map_err(anyhow::Error::from)?;
        if mime == "image/jpeg" && !bytes.is_empty() {
            write_atomic_thumb(thumbs_dir, thumb_path, id, &bytes)?;
        }
        return Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
    }

    let mut decoded = match DynamicImage::from_decoder(decoder) {
        Ok(decoded) => decoded,
        Err(_) => return fallback_small_original(path, mime, file_len),
    };
    decoded.apply_orientation(orientation);

    let resized = if decoded.width() > THUMB_MAX_SIDE_PX || decoded.height() > THUMB_MAX_SIDE_PX {
        decoded.resize(THUMB_MAX_SIDE_PX, THUMB_MAX_SIDE_PX, FilterType::Triangle)
    } else {
        decoded
    };

    let rgb = flatten_to_rgb8(resized);
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, THUMB_JPEG_QUALITY)
        .encode_image(&rgb)
        .map_err(anyhow::Error::from)?;

    write_atomic_thumb(thumbs_dir, thumb_path, id, &jpeg)?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}

fn fallback_small_original(path: &Path, mime: &str, file_len: u64) -> Result<String> {
    if file_len <= THUMB_FALLBACK_MAX_BYTES {
        let bytes = fs::read(path).map_err(anyhow::Error::from)?;
        return Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
    }

    Err(DesktopError::BadRequest("bad picture".into()))
}

fn write_atomic_thumb(thumbs_dir: &Path, thumb_path: &Path, id: &str, jpeg: &[u8]) -> Result<()> {
    fs::create_dir_all(thumbs_dir).map_err(anyhow::Error::from)?;
    let partial = thumbs_dir.join(format!("{id}.{}.part", Uuid::new_v4()));
    let written = fs::write(&partial, jpeg).and_then(|()| fs::rename(&partial, thumb_path));

    if let Err(error) = written {
        let _ = fs::remove_file(&partial);
        return Err(anyhow::Error::from(error).into());
    }

    Ok(())
}

fn flatten_to_rgb8(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }

    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [red, green, blue, alpha] = rgba.get_pixel(x, y).0;
        let fg = u16::from(alpha);
        let bg = 255 - fg;
        let blend = |channel: u8| -> u8 {
            let mixed = (u16::from(channel) * fg + 255 * bg + 127) / 255;
            u8::try_from(mixed).unwrap_or(u8::MAX)
        };
        Rgb([blend(red), blend(green), blend(blue)])
    })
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

const MAX_ZIP_FILES: usize = 200;
const ZIP_DOS_TIME: u16 = 0;
const ZIP_DOS_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;
const ZIP_UTF8_FLAG: u16 = 0x0800;

/// One chat file or `data:` picture included in a saved `.zip` archive.
#[derive(Debug, Clone, Deserialize)]
pub struct ZipSourceFile {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub mime: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

/// Packages `items` into a `.zip` archive in `downloads` under a free name and returns its path.
pub async fn save_files_zip(
    thingy: &Thingy,
    cache: &Path,
    downloads: &Path,
    archive_name: &str,
    items: &[ZipSourceFile],
) -> Result<PathBuf> {
    if items.is_empty() {
        return Err(DesktopError::BadRequest("no files to save".into()));
    }
    if items.len() > MAX_ZIP_FILES {
        return Err(DesktopError::BadRequest("too many files to save".into()));
    }

    let mut raw_names = Vec::with_capacity(items.len());
    let mut payloads = Vec::with_capacity(items.len());

    for item in items {
        if let Some(id) = item.id.as_deref().filter(|value| !value.is_empty()) {
            if !file_id(id) {
                return Err(DesktopError::BadRequest("bad file".into()));
            }
            let entry_name = typed_name(&item.name, item.mime.as_deref());
            let cached_pic = cache.join("pictures").join(id);
            let path = if cached_pic.is_file() {
                cached_pic
            } else {
                cached_file(thingy, cache, id, &item.name, item.mime.as_deref()).await?
            };
            let bytes = fs::read(&path).map_err(anyhow::Error::from)?;
            raw_names.push(entry_name);
            payloads.push(bytes);
        } else if let Some(url) = item.url.as_deref() {
            let (mime, data) = url
                .strip_prefix("data:")
                .and_then(|rest| rest.split_once(";base64,"))
                .filter(|(mime, _)| image_mime(mime))
                .ok_or_else(|| DesktopError::BadRequest("bad picture".into()))?;
            let bytes = STANDARD
                .decode(data)
                .map_err(|_| DesktopError::BadRequest("bad picture".into()))?;
            raw_names.push(picture_name(&item.name, mime));
            payloads.push(bytes);
        } else {
            return Err(DesktopError::BadRequest("bad file".into()));
        }
    }

    let unique_names = deduplicate_zip_names(&raw_names);
    let entries: Vec<(String, Vec<u8>)> = unique_names.into_iter().zip(payloads).collect();
    let archive_bytes = build_zip_archive(&entries)?;
    save_download(
        downloads,
        archive_name,
        Some("application/zip"),
        &archive_bytes,
    )
}

/// Deduplicates colliding archive filenames by numbering colliding entries `01-name`, `02-name`.
pub(crate) fn deduplicate_zip_names(names: &[String]) -> Vec<String> {
    let cleaned: Vec<String> = names.iter().map(|name| file_name(name)).collect();
    let mut counts: HashMap<String, usize> = HashMap::with_capacity(cleaned.len());
    for name in &cleaned {
        *counts.entry(name.to_ascii_lowercase()).or_insert(0) += 1;
    }

    let mut used: HashSet<String> = HashSet::with_capacity(cleaned.len());
    let mut next_seq: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(cleaned.len());

    for name in cleaned {
        let lower = name.to_ascii_lowercase();
        if counts.get(&lower).copied().unwrap_or(0) == 1 && used.insert(lower.clone()) {
            out.push(name);
            continue;
        }

        let seq = next_seq.entry(lower).or_insert(0);
        loop {
            *seq += 1;
            let candidate = format!("{seq:02}-{name}");
            if used.insert(candidate.to_ascii_lowercase()) {
                out.push(candidate);
                break;
            }
        }
    }

    out
}

pub(crate) fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;

    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }

    !crc
}

pub(crate) fn build_zip_archive(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let entry_count = u16::try_from(entries.len())
        .map_err(|_| DesktopError::BadRequest("too many files".into()))?;
    let mut out = Vec::new();
    let mut central = Vec::new();

    for (name, data) in entries {
        let local_offset = u32::try_from(out.len())
            .map_err(|_| DesktopError::BadRequest("archive too large".into()))?;
        let size = u32::try_from(data.len())
            .map_err(|_| DesktopError::BadRequest("file too large".into()))?;
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| DesktopError::BadRequest("file name too long".into()))?;
        let crc = crc32_ieee(data);

        out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_TIME.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&ZIP_DOS_TIME.to_le_bytes());
        central.extend_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| DesktopError::BadRequest("archive too large".into()))?;
    let cd_size = u32::try_from(central.len())
        .map_err(|_| DesktopError::BadRequest("archive too large".into()))?;
    out.extend_from_slice(&central);

    out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());

    Ok(out)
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
