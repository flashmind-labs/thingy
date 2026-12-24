//! The native image clipboard, kept alive while another app requests its
//! contents.

use anyhow::Result;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use anyhow::{Context, ensure};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use arboard::{Clipboard, ImageData};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use image::{ImageFormat, ImageReader, Limits};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::{borrow::Cow, io::Cursor, sync::Mutex};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Default)]
pub(crate) struct ImageClipboard(Mutex<Option<Clipboard>>);

#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Default)]
pub(crate) struct ImageClipboard;

impl ImageClipboard {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(crate) fn copy_png(&self, png: &str) -> Result<()> {
        let image = decode(png)?;
        let mut clipboard = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("clipboard lock poisoned"))?;
        if clipboard.is_none() {
            *clipboard = Some(Clipboard::new().context("open clipboard")?);
        }

        clipboard
            .as_mut()
            .context("clipboard unavailable")?
            .set_image(image)
            .context("copy image")
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(crate) fn copy_png(&self, _png: &str) -> Result<()> {
        Err(anyhow::anyhow!(
            "copying images to clipboard is not supported on mobile"
        ))
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn decode(png: &str) -> Result<ImageData<'static>> {
    ensure!(png.len() <= 24_000_000, "image too large");
    let bytes = STANDARD.decode(png).context("decode image")?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().context("read PNG")?.into_rgba8();
    Ok(ImageData {
        width: usize::try_from(image.width())?,
        height: usize::try_from(image.height())?,
        bytes: Cow::Owned(image.into_raw()),
    })
}
