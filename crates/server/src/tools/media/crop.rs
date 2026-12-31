//! Only the crop and its aligned guide go to the image editor.

use std::{collections::BTreeMap, io::Cursor};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::{
    EDIT_BOX_SCALE, EditBox, ImageEditProfile, ImageOutputFormat, Provider, validate_edit_boxes,
};
use image::{
    DynamicImage, GenericImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits,
    RgbImage, RgbaImage,
    codecs::jpeg::JpegEncoder,
    imageops::{FilterType, resize, sample_bilinear},
    math::Rect,
};
use serde_json::Value;

use super::job::Made;
use crate::tools::files::MAX_FILE;

const MAX_SIDE: u32 = 8192;
const MAX_TILE_PIXELS: u32 = 4096 * 4096;
const MAX_SOURCE_PIXELS: u32 = 32 * 1024 * 1024;
const JPEG_QUALITY: u8 = 92;
const JPEG_QUALITY_STEPS: [u8; 4] = [92, 85, 78, 72];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BaseFormat {
    Jpeg,
    Png,
    Webp,
    Gif,
}

impl BaseFormat {
    fn from_mime(mime: &str) -> Option<Self> {
        let trimmed = mime.trim();
        if trimmed.eq_ignore_ascii_case("image/jpeg") || trimmed.eq_ignore_ascii_case("image/jpg") {
            Some(Self::Jpeg)
        } else if trimmed.eq_ignore_ascii_case("image/png") {
            Some(Self::Png)
        } else if trimmed.eq_ignore_ascii_case("image/webp") {
            Some(Self::Webp)
        } else if trimmed.eq_ignore_ascii_case("image/gif") {
            Some(Self::Gif)
        } else {
            None
        }
    }

    fn from_requested(format: ImageOutputFormat) -> Self {
        match format {
            ImageOutputFormat::Jpeg => Self::Jpeg,
            ImageOutputFormat::Png => Self::Png,
            ImageOutputFormat::Webp => Self::Webp,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct BaseEncoding {
    pub format: Option<BaseFormat>,
    pub bytes: usize,
}

impl BaseEncoding {
    pub(super) fn from_data_url(url: &str) -> Self {
        let Some((header, encoded)) = url
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
        else {
            return Self::default();
        };
        Self {
            format: BaseFormat::from_mime(header),
            bytes: encoded.len() / 4 * 3,
        }
    }
}

pub(super) struct TileModel {
    pub provider: Provider,
    pub model: String,
    pub parameters: Option<BTreeMap<String, Value>>,
}

pub(super) struct Crop {
    base: RgbaImage,
    base_encoding: BaseEncoding,
    frame: Rect,
    regions: Vec<Rect>,
}

impl Crop {
    pub(super) fn prepare(
        images: Vec<String>,
        boxes: Vec<EditBox>,
        model: &TileModel,
    ) -> Result<(Vec<String>, Self)> {
        ensure!(!boxes.is_empty(), "crop_edit requires edit_boxes");
        validate_edit_boxes(&boxes).map_err(anyhow::Error::msg)?;

        let mut images = images.into_iter();
        let base_url = images.next().context("Missing base picture")?;
        let base_encoding = BaseEncoding::from_data_url(&base_url);
        let guide_url = images.next();
        ensure!(
            images.next().is_none(),
            "crop_edit takes a clean base and at most one aligned guide in images."
        );

        let base = picture(&base_url, MAX_SOURCE_PIXELS).context("image 1")?;
        drop(base_url);
        let (width, height) = base.dimensions();
        let regions = boxes
            .into_iter()
            .map(|bounds| region(bounds, width, height))
            .collect::<Result<Vec<_>>>()?;
        let frame = frame(&regions, width, height, model)?;
        ensure!(
            safe_dimensions(frame.width, frame.height, MAX_TILE_PIXELS),
            "The marked area is too large for one tile. Select a smaller area."
        );
        let tile = base
            .view(frame.x, frame.y, frame.width, frame.height)
            .to_image();
        let mut crops = vec![tile_url(&tile)?];
        drop(tile);

        if let Some(url) = guide_url {
            let guide = picture(&url, MAX_TILE_PIXELS).context("image 2")?;
            let (w, h) = guide.dimensions();
            // Both pictures may be rounded independently to whole pixels when scaled down.
            let lhs = u64::from(w) * u64::from(height);
            let rhs = u64::from(h) * u64::from(width);
            let tolerance = u64::from(width) + u64::from(height) + u64::from(w) + u64::from(h);
            ensure!(
                lhs.abs_diff(rhs) * 2 < tolerance,
                "The guide must have the same aspect ratio as image 1."
            );
            // Sample only the tile. Scaling a preview to the full photo can allocate
            // hundreds of megabytes for pixels that will immediately be discarded.
            let marked = RgbaImage::from_fn(frame.width, frame.height, |x, y| {
                let u = ((frame.x + x) as f32 + 0.5) / width as f32;
                let v = ((frame.y + y) as f32 + 0.5) / height as f32;
                sample_bilinear(&guide, u, v).expect("pixel centers lie inside the validated frame")
            });
            crops.push(tile_url(&marked)?);
        }

        Ok((
            crops,
            Self {
                base,
                base_encoding,
                frame,
                regions,
            },
        ))
    }

    pub(super) fn composite(
        mut self,
        mut made: Made,
        requested: Option<ImageOutputFormat>,
    ) -> Result<Made> {
        let frame = self.frame;
        let patch = decode(&made.data, MAX_TILE_PIXELS).context("Invalid edited crop")?;
        let patch = fit(patch, frame.width, frame.height)?;

        for region in self.regions {
            let pixels = patch.view(
                region.x - frame.x,
                region.y - frame.y,
                region.width,
                region.height,
            );
            self.base.copy_from(&*pixels, region.x, region.y)?;
        }

        let (media_type, data) = encode_rgba(self.base, self.base_encoding, requested)?;
        made.data = data;
        made.media_type = media_type;
        Ok(made)
    }
}

/// Preserves the base image's original encoding (`image/jpeg`, `image/png`, `image/webp`, `image/gif`)
/// unless `requested` explicitly asks for another output format.
pub(super) fn normalize_output(
    mut made: Made,
    base: BaseEncoding,
    requested: Option<ImageOutputFormat>,
) -> Result<Made> {
    let target = requested.map(BaseFormat::from_requested).or(base.format);
    let Some(target) = target else {
        return Ok(made);
    };
    let current = BaseFormat::from_mime(&made.media_type);

    if current == Some(target) {
        match target {
            BaseFormat::Jpeg
                if requested.is_some()
                    || base.bytes == 0
                    || made.data.len() <= base.bytes.saturating_mul(3) / 2 =>
            {
                return Ok(made);
            }
            BaseFormat::Webp | BaseFormat::Gif => return Ok(made),
            _ => {}
        }
    }

    let Ok(decoded) = decode(&made.data, MAX_SOURCE_PIXELS) else {
        return Ok(made);
    };
    let (media_type, data) = encode_rgba(decoded, base, requested)?;
    if current == Some(target) && data.len() >= made.data.len() {
        return Ok(made);
    }

    made.data = data;
    made.media_type = media_type;
    Ok(made)
}

fn encode_rgba(
    image: RgbaImage,
    base: BaseEncoding,
    requested: Option<ImageOutputFormat>,
) -> Result<(String, Vec<u8>)> {
    let target = requested
        .map(BaseFormat::from_requested)
        .or(base.format)
        .unwrap_or(BaseFormat::Png);

    match target {
        BaseFormat::Jpeg => {
            let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
            let target_max =
                if requested.is_none() && base.format == Some(BaseFormat::Jpeg) && base.bytes > 0 {
                    Some(base.bytes.saturating_mul(5) / 4)
                } else {
                    None
                };
            Ok(("image/jpeg".into(), jpeg_near(&rgb, target_max)?))
        }
        BaseFormat::Png => {
            if has_transparency(&image) {
                Ok(("image/png".into(), png(&image)?))
            } else {
                let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
                Ok(("image/png".into(), png_rgb(&rgb)?))
            }
        }
        BaseFormat::Webp => {
            let mut bytes = Cursor::new(Vec::new());
            if has_transparency(&image) {
                image.write_to(&mut bytes, ImageFormat::WebP)?;
            } else {
                let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
                rgb.write_to(&mut bytes, ImageFormat::WebP)?;
            }
            Ok(("image/webp".into(), bytes.into_inner()))
        }
        BaseFormat::Gif => {
            let mut bytes = Cursor::new(Vec::new());
            image.write_to(&mut bytes, ImageFormat::Gif)?;
            Ok(("image/gif".into(), bytes.into_inner()))
        }
    }
}

fn has_transparency(image: &RgbaImage) -> bool {
    image.pixels().any(|pixel| pixel.0[3] < u8::MAX)
}

fn jpeg_near(image: &RgbImage, target_max: Option<usize>) -> Result<Vec<u8>> {
    let Some(limit) = target_max else {
        return jpeg_with_quality(image, JPEG_QUALITY);
    };

    let mut last = Vec::new();
    for quality in JPEG_QUALITY_STEPS {
        last = jpeg_with_quality(image, quality)?;
        if last.len() <= limit {
            return Ok(last);
        }
    }

    Ok(last)
}

fn jpeg_with_quality(image: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality).encode_image(image)?;
    Ok(bytes)
}

fn png_rgb(image: &RgbImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

pub(super) fn valid_size(size: &str) -> bool {
    if matches!(size, "0.5K" | "1K" | "2K" | "4K" | "512px") {
        return true;
    }

    let Some((width, height)) = size.split_once(['x', 'X']) else {
        return false;
    };

    match (width.parse(), height.parse()) {
        (Ok(width), Ok(height)) => safe_dimensions(width, height, MAX_TILE_PIXELS),
        _ => false,
    }
}

fn safe_dimensions(width: u32, height: u32, max_pixels: u32) -> bool {
    (1..=MAX_SIDE).contains(&width)
        && (1..=MAX_SIDE).contains(&height)
        && u64::from(width) * u64::from(height) <= u64::from(max_pixels)
}

fn picture(url: &str, max_pixels: u32) -> Result<RgbaImage> {
    ensure!(url.starts_with("data:image/"), "Expected an attached image");
    let (_, encoded) = url
        .split_once(";base64,")
        .context("Expected an attached image")?;
    ensure!(
        encoded.len() as u64 <= MAX_FILE.saturating_mul(4).div_ceil(3) + 4,
        "Image file is too large"
    );
    decode(&STANDARD.decode(encoded)?, max_pixels)
}

fn decode(data: &[u8], max_pixels: u32) -> Result<RgbaImage> {
    ensure!(data.len() as u64 <= MAX_FILE, "Image file is too large");
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure!(
        safe_dimensions(width, height, max_pixels),
        "Image is too large for crop editing"
    );
    let color = decoder.color_type();
    ensure!(
        color.bytes_per_pixel() == color.channel_count(),
        "Crop editing requires 8-bit images"
    );

    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn fit(image: RgbaImage, width: u32, height: u32) -> Result<RgbaImage> {
    if image.dimensions() == (width, height) {
        return Ok(image);
    }

    // The vertical pass allocates an Rgba32F buffer of `image.width() * height` pixels.
    ensure!(
        safe_dimensions(width, height, MAX_TILE_PIXELS)
            && u64::from(image.width()) * u64::from(height) <= u64::from(MAX_TILE_PIXELS) * 2,
        "Image is too large to resize"
    );
    Ok(resize(&image, width, height, FilterType::Lanczos3))
}

fn png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn tile_url(crop: &RgbaImage) -> Result<String> {
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png(crop)?)
    ))
}

fn region(bounds: EditBox, width: u32, height: u32) -> Result<Rect> {
    // Select pixel centers in [min, max). Use integer math for exact half-pixel edges.
    let scale = u64::from(EDIT_BOX_SCALE);
    let edge = |coord: u16, side: u32| {
        u32::try_from((u64::from(coord) * u64::from(side) + (scale - 1) / 2) / scale)
            .expect("normalized box edge cannot exceed u32 image side")
    };
    let x = edge(bounds.xmin, width);
    let y = edge(bounds.ymin, height);
    let width = edge(bounds.xmax, width).saturating_sub(x);
    let height = edge(bounds.ymax, height).saturating_sub(y);
    ensure!(width > 0 && height > 0, "An edit box contains no pixels");
    Ok(Rect {
        x,
        y,
        width,
        height,
    })
}

fn frame(regions: &[Rect], width: u32, height: u32, model: &TileModel) -> Result<Rect> {
    let mut bounds = *regions.first().context("crop_edit requires edit_boxes")?;

    for region in &regions[1..] {
        let right = (bounds.x + bounds.width).max(region.x + region.width);
        let bottom = (bounds.y + bounds.height).max(region.y + region.height);
        bounds.x = bounds.x.min(region.x);
        bounds.y = bounds.y.min(region.y);
        bounds.width = right - bounds.x;
        bounds.height = bottom - bounds.y;
    }

    // Add a quarter of the longer span on each side. Keep a square whenever the selection fits.
    let span = bounds.width.max(bounds.height);
    let padded = span + 2 * span.div_ceil(4);
    let available = width.min(height).min(MAX_TILE_PIXELS.isqrt());
    let choose = |minimum| {
        ImageEditProfile::context_tile_side(
            &model.provider,
            &model.model,
            model.parameters.as_ref(),
            minimum,
            available,
        )
    };
    // Drop optional padding before refusing a selection near an input limit.
    let square = choose(padded.min(available))
        .or_else(|| choose(span.min(available)))
        .context("This selection cannot fit the model's input limits at native resolution")?;
    let side = if span > width.min(height) {
        // A wide or tall selection must use the original aspect ratio at the short edge.
        padded
    } else {
        ensure!(
            square >= span,
            "The marked area exceeds one tile. Select a smaller area."
        );
        square
    };
    let w = side.min(width);
    let h = side.min(height);
    Ok(Rect {
        x: bounds
            .x
            .saturating_sub((w - bounds.width) / 2)
            .min(width - w),
        y: bounds
            .y
            .saturating_sub((h - bounds.height) / 2)
            .min(height - h),
        width: w,
        height: h,
    })
}
