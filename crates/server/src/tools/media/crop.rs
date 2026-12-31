//! Image cropping, pixel-locked feather compositing, and original JPEG compression
//! (quantization tables, chroma subsampling, ICC/EXIF metadata, and untouched native YCbCr pixels).

use std::{collections::BTreeMap, io::Cursor, sync::Arc};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::{
    EDIT_BOX_SCALE, EditBox, ImageEditProfile, ImageOutputFormat, Provider, validate_edit_boxes,
};
use image::{
    DynamicImage, GenericImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits,
    RgbImage, RgbaImage,
    imageops::{FilterType, resize, sample_bilinear},
    math::Rect,
};
use jpeg_encoder::{
    ChromaSubsamplingMethod, ColorType as JpegInputColor, Encoder as CustomJpegEncoder,
    PixelDensity, PixelDensityUnit, QuantizationTableType, SamplingFactor, rgb_to_ycbcr,
};
use serde_json::Value;
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

use super::job::Made;
use crate::tools::files::MAX_FILE;

const MAX_SIDE: u32 = 8192;
const MAX_TILE_PIXELS: u32 = 4096 * 4096;
const MAX_SOURCE_PIXELS: u32 = 32 * 1024 * 1024;
const JPEG_QUALITY: u8 = 92;

/// ITU-T T.81 Figure A.6 zig-zag sequence mapping JPEG DQT stream index -> row-major 8x8 index.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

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

/// Compression and metadata profile extracted directly from an original JPEG container.
#[derive(Debug, Clone)]
pub(super) struct JpegProfile {
    pub width: u32,
    pub height: u32,
    pub progressive: bool,
    pub grayscale: bool,
    pub sampling: SamplingFactor,
    pub luma_qtable: Option<[u16; 64]>,
    pub chroma_qtable: Option<[u16; 64]>,
    pub density: Option<PixelDensity>,
    pub orientation: u8,
    /// Preserved metadata segments (`APP1` EXIF/XMP, `APP2` ICC color profile, `APP13` IPTC).
    pub app_segments: Vec<(u8, Vec<u8>)>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct BaseEncoding {
    pub format: Option<BaseFormat>,
    pub raw_jpeg: Option<Arc<[u8]>>,
    pub jpeg_profile: Option<Arc<JpegProfile>>,
}

impl BaseEncoding {
    pub(super) fn from_data_url(url: &str) -> Self {
        let Some((header, encoded)) = url
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
        else {
            return Self::default();
        };
        let format = BaseFormat::from_mime(header);
        if format == Some(BaseFormat::Jpeg)
            && encoded.len() as u64 <= MAX_FILE.saturating_mul(4).div_ceil(3) + 4
            && let Ok(decoded) = STANDARD.decode(encoded.trim())
        {
            let profile = parse_jpeg_profile(&decoded).map(Arc::new);
            return Self {
                format,
                raw_jpeg: Some(Arc::from(decoded)),
                jpeg_profile: profile,
            };
        }

        Self {
            format,
            raw_jpeg: None,
            jpeg_profile: None,
        }
    }

    fn can_splice_native_ycbcr(&self, width: u32, height: u32) -> bool {
        let Some(profile) = self.jpeg_profile.as_deref() else {
            return false;
        };
        self.raw_jpeg.is_some()
            && !profile.grayscale
            && profile.orientation == 1
            && profile.width == width
            && profile.height == height
    }
}

/// Fast header-only dimension probe for megapixel pricing without decoding pixels.
pub(super) fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let size = imagesize::blob_size(data).ok()?;
    Some((
        u32::try_from(size.width).ok()?,
        u32::try_from(size.height).ok()?,
    ))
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

        let base = match &base_encoding.raw_jpeg {
            Some(bytes) => decode(bytes, MAX_SOURCE_PIXELS).context("image 1")?,
            None => picture(&base_url, MAX_SOURCE_PIXELS).context("image 1")?,
        };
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
        let (width, height) = self.base.dimensions();
        let target = target_format(&self.base_encoding, requested);

        if target == BaseFormat::Jpeg
            && self.base_encoding.can_splice_native_ycbcr(width, height)
            && let Some(raw_jpeg) = &self.base_encoding.raw_jpeg
            && let Some(profile) = &self.base_encoding.jpeg_profile
            && let Ok(mut ycbcr) = decode_native_ycbcr(raw_jpeg, width, height)
        {
            let stride = width as usize * 3;
            for region in &self.regions {
                for dy in 0..region.height {
                    let y = (region.y + dy) as usize;
                    let row_start = y * stride;
                    for dx in 0..region.width {
                        let px = patch.get_pixel(region.x - frame.x + dx, region.y - frame.y + dy);
                        let (cy, cb, cr) = rgb_to_ycbcr(px.0[0], px.0[1], px.0[2]);
                        let idx = row_start + (region.x + dx) as usize * 3;
                        ycbcr[idx] = cy;
                        ycbcr[idx + 1] = cb;
                        ycbcr[idx + 2] = cr;
                    }
                }
            }
            made.data =
                encode_jpeg_buffer(&ycbcr, width, height, JpegInputColor::Ycbcr, Some(profile))?;
            made.media_type = "image/jpeg".into();
            return Ok(made);
        }

        for region in self.regions {
            let pixels = patch.view(
                region.x - frame.x,
                region.y - frame.y,
                region.width,
                region.height,
            );
            self.base.copy_from(&*pixels, region.x, region.y)?;
        }

        let (media_type, data) = encode_rgba(self.base, &self.base_encoding, requested)?;
        made.data = data;
        made.media_type = media_type;
        Ok(made)
    }
}

/// Feathered pixel-lock compositor (`Lock rest`) keeping untouched pixels in the original
/// base encoding (and native YCbCr + original quantization tables for JPEGs) without
/// double-encoding through an intermediate PNG.
pub(super) struct LockedBoxes {
    base: RgbaImage,
    base_encoding: BaseEncoding,
    boxes: Vec<EditBox>,
}

struct FeatherBox {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
}

impl LockedBoxes {
    pub(super) fn prepare(base_url: &str, boxes: Vec<EditBox>) -> Result<Self> {
        ensure!(!boxes.is_empty(), "LockedBoxes requires edit_boxes");
        validate_edit_boxes(&boxes).map_err(anyhow::Error::msg)?;
        let base_encoding = BaseEncoding::from_data_url(base_url);
        let base = match &base_encoding.raw_jpeg {
            Some(bytes) => decode(bytes, MAX_SOURCE_PIXELS).context("image 1")?,
            None => picture(base_url, MAX_SOURCE_PIXELS).context("image 1")?,
        };
        Ok(Self {
            base,
            base_encoding,
            boxes,
        })
    }

    pub(super) fn composite(
        mut self,
        mut made: Made,
        requested: Option<ImageOutputFormat>,
    ) -> Result<Made> {
        let (width, height) = self.base.dimensions();
        let edited_raw = decode(&made.data, MAX_SOURCE_PIXELS).context("Invalid edited image")?;
        let edited = fit_full(edited_raw, width, height)?;

        let max_dim = width.max(height) as f32;
        let pad = (max_dim * 0.025).max(8.0);
        let feather = (max_dim * 0.035).max(12.0);
        let scale = f32::from(EDIT_BOX_SCALE);

        let regions: Vec<FeatherBox> = self
            .boxes
            .iter()
            .map(|b| {
                let x0 = (f32::from(b.xmin) / scale) * (width as f32) - pad;
                let y0 = (f32::from(b.ymin) / scale) * (height as f32) - pad;
                let x1 = (f32::from(b.xmax) / scale) * (width as f32) + pad;
                let y1 = (f32::from(b.ymax) / scale) * (height as f32) + pad;
                FeatherBox {
                    x0,
                    y0,
                    x1,
                    y1,
                    min_x: (x0 - feather).floor().max(0.0) as u32,
                    min_y: (y0 - feather).floor().max(0.0) as u32,
                    max_x: ((x1 + feather).ceil().max(0.0) as u32).min(width),
                    max_y: ((y1 + feather).ceil().max(0.0) as u32).min(height),
                }
            })
            .collect();

        let union_min_x = regions.iter().map(|r| r.min_x).min().unwrap_or(0);
        let union_min_y = regions.iter().map(|r| r.min_y).min().unwrap_or(0);
        let union_max_x = regions.iter().map(|r| r.max_x).max().unwrap_or(0);
        let union_max_y = regions.iter().map(|r| r.max_y).max().unwrap_or(0);

        let alpha_at = |x: u32, y: u32| -> f32 {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let mut alpha = 0.0_f32;
            for region in &regions {
                if x < region.min_x || x >= region.max_x || y < region.min_y || y >= region.max_y {
                    continue;
                }
                let dx = (region.x0 - fx).max(0.0).max(fx - region.x1);
                let dy = (region.y0 - fy).max(0.0).max(fy - region.y1);
                let dist = dx.hypot(dy);
                if dist <= 0.0 {
                    return 1.0;
                }
                if dist < feather {
                    let t = dist / feather;
                    let smooth = 1.0 - t * t * (3.0 - 2.0 * t);
                    alpha = alpha.max(smooth);
                }
            }
            alpha
        };

        let target = target_format(&self.base_encoding, requested);
        if target == BaseFormat::Jpeg
            && self.base_encoding.can_splice_native_ycbcr(width, height)
            && let Some(raw_jpeg) = &self.base_encoding.raw_jpeg
            && let Some(profile) = &self.base_encoding.jpeg_profile
            && let Ok(mut ycbcr) = decode_native_ycbcr(raw_jpeg, width, height)
        {
            let stride = width as usize * 3;
            for y in union_min_y..union_max_y {
                let row_start = y as usize * stride;
                for x in union_min_x..union_max_x {
                    let alpha = alpha_at(x, y);
                    if alpha <= 0.0 {
                        continue;
                    }
                    let ed = edited.get_pixel(x, y);
                    let (ey, ecb, ecr) = rgb_to_ycbcr(ed.0[0], ed.0[1], ed.0[2]);
                    let idx = row_start + x as usize * 3;
                    if alpha >= 1.0 {
                        ycbcr[idx] = ey;
                        ycbcr[idx + 1] = ecb;
                        ycbcr[idx + 2] = ecr;
                    } else {
                        for (slot, target_val) in [ey, ecb, ecr].into_iter().enumerate() {
                            let b = f32::from(ycbcr[idx + slot]);
                            let e = f32::from(target_val);
                            ycbcr[idx + slot] =
                                (b + (e - b) * alpha).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }

            made.data =
                encode_jpeg_buffer(&ycbcr, width, height, JpegInputColor::Ycbcr, Some(profile))?;
            made.media_type = "image/jpeg".into();
            return Ok(made);
        }

        for y in union_min_y..union_max_y {
            for x in union_min_x..union_max_x {
                let alpha = alpha_at(x, y);
                if alpha <= 0.0 {
                    continue;
                }
                let ed = *edited.get_pixel(x, y);
                let base_px = self.base.get_pixel_mut(x, y);
                if alpha >= 1.0 {
                    *base_px = ed;
                } else {
                    for ch in 0..4 {
                        let b = f32::from(base_px.0[ch]);
                        let e = f32::from(ed.0[ch]);
                        base_px.0[ch] = (b + (e - b) * alpha).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }

        let (media_type, data) = encode_rgba(self.base, &self.base_encoding, requested)?;
        made.data = data;
        made.media_type = media_type;
        Ok(made)
    }
}

/// Preserves the base image's original encoding (`image/jpeg` with its quantization tables,
/// chroma subsampling and EXIF/ICC metadata, or `image/png`, `image/webp`, `image/gif`)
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
            // If we have the original JPEG's profile (quantization tables, subsampling, ICC/EXIF),
            // always re-apply that profile unless the user explicitly requested a raw format override
            // without a JPEG base.
            BaseFormat::Jpeg if base.jpeg_profile.is_none() && requested.is_some() => {
                return Ok(made);
            }
            BaseFormat::Webp | BaseFormat::Gif => return Ok(made),
            _ => {}
        }
    }

    let Ok(decoded) = decode(&made.data, MAX_SOURCE_PIXELS) else {
        return Ok(made);
    };
    let (media_type, data) = encode_rgba(decoded, &base, requested)?;
    if current == Some(target) && base.jpeg_profile.is_none() && data.len() >= made.data.len() {
        return Ok(made);
    }

    made.data = data;
    made.media_type = media_type;
    Ok(made)
}

fn target_format(base: &BaseEncoding, requested: Option<ImageOutputFormat>) -> BaseFormat {
    requested
        .map(BaseFormat::from_requested)
        .or(base.format)
        .unwrap_or(BaseFormat::Png)
}

fn encode_rgba(
    image: RgbaImage,
    base: &BaseEncoding,
    requested: Option<ImageOutputFormat>,
) -> Result<(String, Vec<u8>)> {
    let target = target_format(base, requested);

    match target {
        BaseFormat::Jpeg => {
            let (width, height) = image.dimensions();
            let profile = base.jpeg_profile.as_deref();
            let bytes = if profile.is_some_and(|p| p.grayscale) {
                let gray = DynamicImage::ImageRgba8(image).into_luma8();
                encode_jpeg_buffer(gray.as_raw(), width, height, JpegInputColor::Luma, profile)?
            } else {
                let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
                encode_jpeg_buffer(rgb.as_raw(), width, height, JpegInputColor::Rgb, profile)?
            };
            Ok(("image/jpeg".into(), bytes))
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

fn encode_jpeg_buffer(
    pixels: &[u8],
    width: u32,
    height: u32,
    color: JpegInputColor,
    profile: Option<&JpegProfile>,
) -> Result<Vec<u8>> {
    let w = u16::try_from(width).context("JPEG width exceeds 65535")?;
    let h = u16::try_from(height).context("JPEG height exceeds 65535")?;
    let mut out = Vec::new();
    let mut encoder = CustomJpegEncoder::new(&mut out, JPEG_QUALITY);
    encoder.set_optimized_huffman_tables(true);
    encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);

    if let Some(profile) = profile {
        encoder.set_sampling_factor(profile.sampling);
        encoder.set_progressive(profile.progressive);
        if let Some(density) = profile.density {
            encoder.set_density(density);
        }
        if let Some(luma) = profile.luma_qtable {
            let chroma = profile.chroma_qtable.unwrap_or(luma);
            encoder.set_quantization_tables(
                QuantizationTableType::Custom(Box::new(luma)),
                QuantizationTableType::Custom(Box::new(chroma)),
            );
        }
        for (nr, payload) in &profile.app_segments {
            let _ = encoder.add_app_segment(*nr, payload.clone());
        }
    } else {
        encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
    }

    encoder
        .encode(pixels, w, h, color)
        .map_err(|err| anyhow::anyhow!("JPEG encode failed: {err}"))?;
    Ok(out)
}

fn decode_native_ycbcr(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::YCbCr)
        .set_max_width(MAX_SIDE as usize)
        .set_max_height(MAX_SIDE as usize);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder
        .decode()
        .map_err(|err| anyhow::anyhow!("native YCbCr JPEG decode failed: {err}"))?;
    let expected = width as usize * height as usize * 3;
    ensure!(pixels.len() == expected, "unexpected YCbCr buffer length");
    Ok(pixels)
}

/// Parses a JPEG file's quantization tables (`DQT`), frame subsampling & mode (`SOF0..SOF2`),
/// JFIF pixel density (`APP0`), EXIF orientation (`APP1`), and ICC/EXIF/XMP/IPTC metadata segments.
pub(super) fn parse_jpeg_profile(data: &[u8]) -> Option<JpegProfile> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }

    let mut pos = 2usize;
    let mut qtables: [Option<[u16; 64]>; 4] = [None, None, None, None];
    let mut width = 0u32;
    let mut height = 0u32;
    let mut progressive = false;
    let mut grayscale = false;
    let mut sampling = SamplingFactor::R_4_2_0;
    let mut comp_qt: [usize; 3] = [0, 1, 1];
    let mut saw_sof = false;
    let mut density = None;
    let mut orientation = 1u8;
    let mut app_segments: Vec<(u8, Vec<u8>)> = Vec::new();

    while pos + 1 < data.len() {
        if data[pos] != 0xFF {
            pos += 1;
            continue;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;

        // Standalone markers without a length payload, or end/scan markers.
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if pos + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            break;
        }
        let payload = &data[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            // APP0: JFIF pixel density
            0xE0 if payload.starts_with(b"JFIF\0") && payload.len() >= 12 => {
                let unit_byte = payload[7];
                let xd = u16::from_be_bytes([payload[8], payload[9]]);
                let yd = u16::from_be_bytes([payload[10], payload[11]]);
                if xd > 0 && yd > 0 {
                    let unit = match unit_byte {
                        1 => PixelDensityUnit::Inches,
                        2 => PixelDensityUnit::Centimeters,
                        _ => PixelDensityUnit::PixelAspectRatio,
                    };
                    density = Some(PixelDensity {
                        density: (xd, yd),
                        unit,
                    });
                }
            }
            // APP1: EXIF or XMP
            0xE1 if payload.len() <= 65533 => {
                if payload.starts_with(b"Exif\0\0") {
                    let mut normalized = payload.to_vec();
                    if let Some(orig) = normalize_exif_orientation(&mut normalized[6..]) {
                        orientation = orig;
                    }
                    app_segments.push((1, normalized));
                } else {
                    app_segments.push((1, payload.to_vec()));
                }
            }
            // APP2..APP13 (ICC_PROFILE in APP2, IPTC in APP13, etc.). Skip APP14 (Adobe color transform).
            0xE2..=0xED | 0xEF if payload.len() <= 65533 => {
                app_segments.push((marker - 0xE0, payload.to_vec()));
            }
            // DQT: Quantization tables
            0xDB => {
                let mut off = 0usize;
                while off < payload.len() {
                    let info = payload[off];
                    off += 1;
                    let precision = info >> 4;
                    let table_id = usize::from(info & 0x0F);
                    let need = if precision == 0 { 64 } else { 128 };
                    if off + need > payload.len() {
                        break;
                    }
                    let mut row_major = [1u16; 64];
                    for z in 0..64 {
                        let val = if precision == 0 {
                            u16::from(payload[off + z])
                        } else {
                            u16::from_be_bytes([payload[off + z * 2], payload[off + z * 2 + 1]])
                        };
                        row_major[ZIGZAG[z]] = val.max(1);
                    }
                    off += need;
                    if table_id < qtables.len() {
                        qtables[table_id] = Some(row_major);
                    }
                }
            }
            // SOF0 (Baseline), SOF1 (Extended sequential), SOF2 (Progressive)
            0xC0..=0xC2 if payload.len() >= 6 => {
                let precision = payload[0];
                if precision != 8 {
                    return None;
                }
                height = u32::from(u16::from_be_bytes([payload[1], payload[2]]));
                width = u32::from(u16::from_be_bytes([payload[3], payload[4]]));
                let num_comp = usize::from(payload[5]);
                if payload.len() < 6 + num_comp * 3 {
                    return None;
                }
                progressive = marker == 0xC2;
                saw_sof = true;
                if num_comp == 1 {
                    grayscale = true;
                    sampling = SamplingFactor::F_1_1;
                    comp_qt[0] = usize::from(payload[8]);
                } else if num_comp == 3 {
                    grayscale = false;
                    let h0 = payload[7] >> 4;
                    let v0 = payload[7] & 0x0F;
                    comp_qt[0] = usize::from(payload[8]);
                    let h1 = (payload[10] >> 4).max(1);
                    let v1 = (payload[10] & 0x0F).max(1);
                    comp_qt[1] = usize::from(payload[11]);
                    comp_qt[2] = usize::from(payload[14]);
                    let hr = (h0 / h1).max(1);
                    let vr = (v0 / v1).max(1);
                    sampling =
                        SamplingFactor::from_factors(hr, vr).unwrap_or(SamplingFactor::R_4_2_0);
                } else {
                    return None;
                }
            }
            _ => {}
        }
    }

    if !saw_sof || width == 0 || height == 0 {
        return None;
    }

    let luma_qtable = qtables.get(comp_qt[0]).copied().flatten();
    let chroma_qtable = qtables.get(comp_qt[1]).copied().flatten().or(luma_qtable);

    Some(JpegProfile {
        width,
        height,
        progressive,
        grayscale,
        sampling,
        luma_qtable,
        chroma_qtable,
        density,
        orientation,
        app_segments,
    })
}

/// Reads the TIFF IFD0 Orientation tag (`0x0112`) from an EXIF TIFF payload and resets it
/// in-place to `1` so upright decoded pixels are never rotated a second time by viewers.
fn normalize_exif_orientation(tiff: &mut [u8]) -> Option<u8> {
    if tiff.len() < 8 {
        return None;
    }
    let le = match &tiff[0..4] {
        [b'I', b'I', 0x2A, 0x00] => true,
        [b'M', b'M', 0x00, 0x2A] => false,
        _ => return None,
    };
    let read_u16 = |buf: &[u8], at: usize| -> u16 {
        if le {
            u16::from_le_bytes([buf[at], buf[at + 1]])
        } else {
            u16::from_be_bytes([buf[at], buf[at + 1]])
        }
    };
    let read_u32 = |buf: &[u8], at: usize| -> u32 {
        let bytes = [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]];
        if le {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    };

    let ifd0 = read_u32(tiff, 4) as usize;
    if ifd0 + 2 > tiff.len() {
        return None;
    }
    let count = usize::from(read_u16(tiff, ifd0));
    let entries_start = ifd0 + 2;
    for i in 0..count {
        let entry = entries_start + i * 12;
        if entry + 12 > tiff.len() {
            break;
        }
        let tag = read_u16(tiff, entry);
        let field_type = read_u16(tiff, entry + 2);
        let value_count = read_u32(tiff, entry + 4);
        if tag == 0x0112 && field_type == 3 && value_count == 1 {
            let current = read_u16(tiff, entry + 8);
            let one = if le {
                1u16.to_le_bytes()
            } else {
                1u16.to_be_bytes()
            };
            tiff[entry + 8] = one[0];
            tiff[entry + 9] = one[1];
            return u8::try_from(current).ok();
        }
    }
    None
}

fn has_transparency(image: &RgbaImage) -> bool {
    image.pixels().any(|pixel| pixel.0[3] < u8::MAX)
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
    decode(&STANDARD.decode(encoded.trim())?, max_pixels)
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
        "Image is too large for editing"
    );
    let color = decoder.color_type();
    ensure!(
        color.bytes_per_pixel() == color.channel_count(),
        "Image editing requires 8-bit images"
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

    ensure!(
        safe_dimensions(width, height, MAX_TILE_PIXELS)
            && u64::from(image.width()) * u64::from(height) <= u64::from(MAX_TILE_PIXELS) * 2,
        "Image is too large to resize"
    );
    Ok(resize(&image, width, height, FilterType::Lanczos3))
}

fn fit_full(image: RgbaImage, width: u32, height: u32) -> Result<RgbaImage> {
    if image.dimensions() == (width, height) {
        return Ok(image);
    }

    ensure!(
        safe_dimensions(width, height, MAX_SOURCE_PIXELS)
            && u64::from(image.width()) * u64::from(height) <= u64::from(MAX_SOURCE_PIXELS) * 2,
        "Edited image is too large to resize onto base picture"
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
    let square = choose(padded.min(available))
        .or_else(|| choose(span.min(available)))
        .context("This selection cannot fit the model's input limits at native resolution")?;
    let side = if span > width.min(height) {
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
