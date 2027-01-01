//! Image cropping, pixel-locked feather compositing, and original JPEG compression
//! (quantization tables, chroma subsampling, ICC/EXIF metadata, and untouched native YCbCr pixels).

use std::{borrow::Cow, collections::BTreeMap, io::Cursor, sync::Arc};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::types::{
    ContentPart, EDIT_BOX_SCALE, EditBox, ImageEditProfile, ImageOutputFormat, Provider,
    validate_edit_boxes,
};
use image::{
    DynamicImage, GenericImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits,
    RgbImage, RgbaImage,
    imageops::{FilterType, resize, sample_bilinear},
    math::Rect,
    metadata::Orientation,
};
use jpeg_encoder::{
    ChromaSubsamplingMethod, ColorType as JpegInputColor, Encoder as CustomJpegEncoder,
    PixelDensity, PixelDensityUnit, QuantizationTableType, SamplingFactor, rgb_to_ycbcr,
};
use serde_json::{Value, json};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

use super::job::Made;
use crate::{
    agent::images::{MAX_IMAGE_BYTES, PICTURE_SIDE},
    apps::kept::{jpeg as encode_preview_jpeg, opaque},
    tools::files::MAX_FILE,
};

const MAX_SIDE: u32 = 8192;
const MAX_TILE_PIXELS: u32 = 4096 * 4096;
const MAX_SOURCE_PIXELS: u32 = 64 * 1024 * 1024;
const MAX_REFERENCE_DATA_URI_BYTES: usize = 5 * 1024 * 1024;
const REFERENCE_FALLBACK_SIDES_PX: [u32; 4] = [3200, 2560, 2048, 1600];
const JPEG_QUALITY: u8 = 92;

pub(crate) const MAX_EDIT_POLYGONS: usize = 16;
pub(crate) const MIN_EDIT_POLYGON_POINTS: usize = 3;
pub(crate) const MAX_EDIT_POLYGON_POINTS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditPoint {
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditPolygon {
    pub points: Vec<EditPoint>,
}

pub(crate) fn validate_edit_polygons(polygons: &[EditPolygon]) -> Result<(), &'static str> {
    if polygons.len() > MAX_EDIT_POLYGONS {
        return Err("edit_polygons supports at most 16 polygons.");
    }

    for polygon in polygons {
        if !(MIN_EDIT_POLYGON_POINTS..=MAX_EDIT_POLYGON_POINTS).contains(&polygon.points.len()) {
            return Err("Each edit polygon requires 3 to 256 points.");
        }

        let mut min_x = u16::MAX;
        let mut max_x = 0u16;
        let mut min_y = u16::MAX;
        let mut max_y = 0u16;
        for pt in &polygon.points {
            if pt.x > EDIT_BOX_SCALE || pt.y > EDIT_BOX_SCALE {
                return Err("Edit polygon points must lie within 0..=1000.");
            }

            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }

        if min_x >= max_x || min_y >= max_y {
            return Err("Each edit polygon must have non-zero width and height.");
        }
    }

    Ok(())
}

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

/// Per-model input constraints and supported output/crop tiers derived from live provider catalogs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelInputSpec {
    pub max_images: Option<u32>,
    pub max_input_pixels: Option<u64>,
    pub min_input_edge: Option<u32>,
    pub input_divisor: Option<u32>,
    pub resolutions: Vec<String>,
    pub aspect_ratios: Vec<String>,
    pub crop_tiers: Vec<u32>,
}

/// Normalized sub-rectangle inside a padded model input image, used to crop letterbox padding
/// back out before pixel-lock compositing or base format normalization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct AdaptedPad {
    pub u0: f64,
    pub v0: f64,
    pub uw: f64,
    pub vh: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AdaptedGeometry {
    pub content_width: u32,
    pub content_height: u32,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub pad_x: u32,
    pub pad_y: u32,
    pub matched_aspect: Option<String>,
}

pub(super) struct AdaptedReferences {
    pub images: Vec<String>,
    pub prompt: String,
    pub aspect_ratio: Option<String>,
    pub pad: Option<AdaptedPad>,
}

fn param_u64(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        value
            .as_str()
            .and_then(|raw| raw.trim().parse::<u64>().ok())
    })
}

fn param_u32(value: &Value) -> Option<u32> {
    param_u64(value).and_then(|v| u32::try_from(v).ok())
}

fn string_list(value: &Value) -> Vec<String> {
    let arr = value
        .as_array()
        .or_else(|| value.get("values").and_then(Value::as_array));
    arr.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn canonical_resolution_tier(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "512" | "0.5K" | "0.5k" | "512px" => Some("512"),
        "1K" | "1k" => Some("1K"),
        "2K" | "2k" => Some("2K"),
        "4K" | "4k" => Some("4K"),
        _ => None,
    }
}

/// Normalizes provider parameter maps so `ImageEditProfile::context_tile_side` also sees
/// Venice's plural `resolutions` array and explicit `max_pixels` / `min_edge` overrides.
pub(super) fn normalize_model_parameters(
    raw: Option<&BTreeMap<String, Value>>,
    is_dalle2: bool,
) -> Option<BTreeMap<String, Value>> {
    let mut map = raw.cloned().unwrap_or_default();
    if !map.contains_key("resolution")
        && let Some(venice_res) = map.get("resolutions").cloned()
        && venice_res.is_array()
    {
        map.insert("resolution".to_owned(), json!({ "values": venice_res }));
    }
    if is_dalle2 {
        map.entry("max_pixels".to_owned())
            .or_insert_with(|| json!(1_048_576_u64));
        map.entry("size".to_owned())
            .or_insert_with(|| json!({ "values": ["256x256", "512x512", "1024x1024"] }));
    }
    (!map.is_empty()).then_some(map)
}

fn is_openai_provider(provider: &Provider) -> bool {
    matches!(provider, Provider::OpenAi)
        || matches!(provider, Provider::Custom(slug) if slug == "openai")
}

impl ModelInputSpec {
    pub(crate) fn from_model(
        provider: &Provider,
        model: &str,
        max_images_hint: Option<u32>,
        raw_params: Option<&BTreeMap<String, Value>>,
    ) -> Self {
        let lower = model.trim().to_ascii_lowercase();
        let is_dalle2 = is_openai_provider(provider) && lower.contains("dall-e-2");
        let norm_params = normalize_model_parameters(raw_params, is_dalle2);
        let profile = ImageEditProfile::for_model(provider, model);

        let refs_param = raw_params.and_then(|p| p.get("input_references"));
        let max_images = refs_param
            .and_then(|v| v.get("max"))
            .and_then(param_u32)
            .or_else(|| {
                raw_params.and_then(|p| {
                    p.get("maxInputImages")
                        .or_else(|| p.get("max_input_images"))
                        .and_then(param_u32)
                })
            })
            .filter(|&n| n > 0)
            .or_else(|| max_images_hint.filter(|&n| n > 0))
            .or(if is_dalle2 { Some(1) } else { None });

        let reported_max_px = refs_param
            .and_then(|v| v.get("max_pixels"))
            .or_else(|| raw_params.and_then(|p| p.get("max_pixels").or_else(|| p.get("maxPixels"))))
            .and_then(param_u64)
            .filter(|&px| px > 0)
            .or(if is_dalle2 { Some(1_048_576) } else { None });
        let server_cap = u64::from(MAX_TILE_PIXELS);
        let max_input_pixels = Some(reported_max_px.map_or(server_cap, |px| px.min(server_cap)));

        let min_input_edge = refs_param
            .and_then(|v| v.get("min_edge"))
            .or_else(|| raw_params.and_then(|p| p.get("min_edge").or_else(|| p.get("minEdge"))))
            .and_then(param_u32)
            .filter(|&edge| (2..=2048).contains(&edge));

        let input_divisor = raw_params
            .and_then(|p| {
                p.get("widthHeightDivisor")
                    .or_else(|| p.get("width_height_divisor"))
            })
            .and_then(param_u32)
            .filter(|&div| (2..=128).contains(&div));

        let resolutions = if !profile.supports_resolution {
            Vec::new()
        } else if is_openai_provider(provider) {
            vec!["1024x1024".to_owned()]
        } else if let Some(params) = raw_params
            && !params.is_empty()
        {
            let raw_res = params
                .get("resolution")
                .or_else(|| params.get("resolutions"))
                .map(string_list)
                .unwrap_or_default();
            let mut canonical = Vec::new();
            for tier in ["512", "1K", "2K", "4K"] {
                if raw_res
                    .iter()
                    .any(|item| canonical_resolution_tier(item) == Some(tier))
                {
                    canonical.push(tier.to_owned());
                }
            }
            canonical
        } else if lower.contains("gemini-3.1-flash-lite") || lower.contains("gemini-2.5-flash") {
            vec!["1K".to_owned()]
        } else if lower.contains("gemini-3.1-flash-image") {
            vec![
                "512".to_owned(),
                "1K".to_owned(),
                "2K".to_owned(),
                "4K".to_owned(),
            ]
        } else if lower.contains("qwen-image")
            || lower.contains("flux-2")
            || lower.contains("flux.2")
            || lower.contains("grok-imagine")
        {
            vec!["1K".to_owned(), "2K".to_owned()]
        } else {
            vec!["1K".to_owned(), "2K".to_owned(), "4K".to_owned()]
        };

        let aspect_ratios = if is_dalle2 {
            vec!["1:1".to_owned()]
        } else if let Some(params) = raw_params {
            params
                .get("aspect_ratio")
                .or_else(|| params.get("aspectRatios"))
                .or_else(|| params.get("aspect_ratios"))
                .map(string_list)
                .unwrap_or_default()
        } else if is_openai_provider(provider) {
            vec![
                "auto".to_owned(),
                "1:1".to_owned(),
                "3:2".to_owned(),
                "2:3".to_owned(),
            ]
        } else {
            Vec::new()
        };

        let max_crop = max_input_pixels
            .and_then(|px| u32::try_from(px.isqrt()).ok())
            .unwrap_or(4096)
            .min(MAX_TILE_PIXELS.isqrt());
        let mut crop_tiers = Vec::new();
        let mut probe = 1u32;
        while probe <= max_crop {
            let Some(side) = ImageEditProfile::context_tile_side(
                provider,
                model,
                norm_params.as_ref(),
                probe,
                max_crop,
            ) else {
                break;
            };
            if side == probe && !crop_tiers.is_empty() {
                break;
            }
            if crop_tiers.last().copied() != Some(side) {
                crop_tiers.push(side);
            }
            if side >= max_crop {
                break;
            }
            probe = side.saturating_add(1);
        }
        if crop_tiers.is_empty() && max_crop > 0 {
            crop_tiers.push(max_crop.min(1024));
        }

        Self {
            max_images,
            max_input_pixels,
            min_input_edge,
            input_divisor,
            resolutions,
            aspect_ratios,
            crop_tiers,
        }
    }

    /// Maps or clamps a requested `size` tier to the closest resolution tier `self` accepts,
    /// returning `None` when the model chooses its output resolution automatically.
    pub(crate) fn adapt_resolution(
        &self,
        requested: Option<&str>,
        supports_resolution: bool,
    ) -> Option<String> {
        if !supports_resolution {
            return None;
        }
        let raw = requested?.trim();
        if raw.is_empty() || self.resolutions.is_empty() {
            return None;
        }
        if self.resolutions.iter().any(|item| item == "1024x1024") {
            return Some("1024x1024".to_owned());
        }
        if let Some(exact) = self
            .resolutions
            .iter()
            .find(|item| item.eq_ignore_ascii_case(raw))
        {
            return Some(exact.clone());
        }
        let Some(canon) = canonical_resolution_tier(raw) else {
            return Some(raw.to_owned());
        };
        if let Some(exact) = self.resolutions.iter().find(|item| item.as_str() == canon) {
            return Some(exact.clone());
        }
        let rank = |tier: &str| -> i32 {
            match tier {
                "512" => 512,
                "1K" | "1024x1024" => 1024,
                "2K" => 2048,
                "4K" => 4096,
                _ => 1024,
            }
        };
        let target = rank(canon);
        // Prefer the highest tier `<= target`, else the smallest supported tier above `target`.
        self.resolutions
            .iter()
            .filter(|tier| rank(tier) <= target)
            .max_by_key(|tier| rank(tier))
            .or_else(|| self.resolutions.iter().min_by_key(|tier| rank(tier)))
            .cloned()
    }
}

fn parse_aspect_pair(raw: &str) -> Option<(u32, u32)> {
    let (w, h) = raw.trim().split_once(':')?;
    let rw = w.trim().parse::<u32>().ok()?;
    let rh = h.trim().parse::<u32>().ok()?;
    (rw > 0 && rh > 0 && rw <= 100 && rh <= 100).then_some((rw, rh))
}

/// Computes how an input image of `(width, height)` is scaled, divisor-aligned, or aspect-padded
/// to satisfy `spec` while preserving native aspect ratio inside `(content_width, content_height)`.
pub(crate) fn compute_adapted_geometry(
    width: u32,
    height: u32,
    spec: &ModelInputSpec,
) -> AdaptedGeometry {
    let width = width.max(1);
    let height = height.max(1);
    let max_px = spec
        .max_input_pixels
        .unwrap_or(u64::from(MAX_TILE_PIXELS))
        .min(u64::from(MAX_TILE_PIXELS))
        .max(1);

    let mut scale = 1.0_f64;
    if let Some(min_edge) = spec.min_input_edge {
        let min_dim = width.min(height);
        if min_dim < min_edge {
            scale = f64::from(min_edge) / f64::from(min_dim);
        }
    }
    let scaled_area = (f64::from(width) * scale) * (f64::from(height) * scale);
    if scaled_area > max_px as f64 {
        scale *= (max_px as f64 / scaled_area).sqrt();
    }
    let scaled_side = f64::from(width.max(height)) * scale;
    if scaled_side > f64::from(MAX_SIDE) {
        scale *= f64::from(MAX_SIDE) / scaled_side;
    }

    let mut content_w = ((f64::from(width) * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut content_h = ((f64::from(height) * scale).round() as u32).clamp(1, MAX_SIDE);
    while u64::from(content_w) * u64::from(content_h) > max_px {
        if content_w >= content_h && content_w > 1 {
            content_w -= 1;
        } else if content_h > 1 {
            content_h -= 1;
        } else {
            break;
        }
    }

    let allows_auto = spec.aspect_ratios.is_empty()
        || spec
            .aspect_ratios
            .iter()
            .any(|r| r.eq_ignore_ascii_case("auto"));
    let parsed_ratios: Vec<(&str, u32, u32)> = if allows_auto {
        Vec::new()
    } else {
        spec.aspect_ratios
            .iter()
            .filter_map(|raw| parse_aspect_pair(raw).map(|(rw, rh)| (raw.as_str(), rw, rh)))
            .collect()
    };

    let mut canvas_w = content_w;
    let mut canvas_h = content_h;
    let mut matched_aspect = None;

    if !parsed_ratios.is_empty() {
        let cur = f64::from(content_w) / f64::from(content_h);
        let near = parsed_ratios
            .iter()
            .filter_map(|&(label, rw, rh)| {
                let target = f64::from(rw) / f64::from(rh);
                let rel = ((cur - target) / target).abs();
                (rel <= 0.02).then_some((label, rel))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));

        if let Some((label, _)) = near {
            matched_aspect = Some(label.to_owned());
        } else if let Some((label, mut best_w, mut best_h)) = parsed_ratios
            .iter()
            .map(|&(label, rw, rh)| {
                let target = f64::from(rw) / f64::from(rh);
                let (cw, ch) = if cur >= target {
                    let ch = ((f64::from(content_w) / target).round() as u32).max(content_h);
                    (content_w, ch)
                } else {
                    let cw = ((f64::from(content_h) * target).round() as u32).max(content_w);
                    (cw, content_h)
                };
                (label, cw, ch)
            })
            .min_by_key(|&(_, cw, ch)| u64::from(cw) * u64::from(ch))
        {
            let padded_area = u64::from(best_w) * u64::from(best_h);
            let max_dim = best_w.max(best_h);
            if padded_area > max_px || max_dim > MAX_SIDE {
                let area_shrink = (max_px as f64 / padded_area as f64).sqrt();
                let side_shrink = f64::from(MAX_SIDE) / f64::from(max_dim);
                let shrink = area_shrink.min(side_shrink).min(1.0);
                content_w = ((f64::from(content_w) * shrink).floor() as u32).max(1);
                content_h = ((f64::from(content_h) * shrink).floor() as u32).max(1);
                best_w = ((f64::from(best_w) * shrink).floor() as u32).max(content_w);
                best_h = ((f64::from(best_h) * shrink).floor() as u32).max(content_h);
                while u64::from(best_w) * u64::from(best_h) > max_px {
                    if best_w >= best_h && best_w > 1 {
                        best_w -= 1;
                        content_w = content_w.min(best_w);
                    } else if best_h > 1 {
                        best_h -= 1;
                        content_h = content_h.min(best_h);
                    } else {
                        break;
                    }
                }
            }
            canvas_w = best_w;
            canvas_h = best_h;
            matched_aspect = Some(label.to_owned());
        }
    }

    if let Some(div) = spec.input_divisor.filter(|&d| d > 1) {
        let align = |v: u32| -> u32 { if v < div { div } else { (v / div) * div } };
        if canvas_w == content_w && canvas_h == content_h {
            let mut aw = align(content_w);
            let mut ah = align(content_h);
            if let Some(min_edge) = spec.min_input_edge {
                while aw.min(ah) < min_edge && u64::from(aw + div) * u64::from(ah + div) <= max_px {
                    if aw < min_edge {
                        aw += div;
                    }
                    if ah < min_edge {
                        ah += div;
                    }
                }
            }
            content_w = aw;
            content_h = ah;
            canvas_w = aw;
            canvas_h = ah;
        } else {
            canvas_w = align(canvas_w).max(div);
            canvas_h = align(canvas_h).max(div);
            content_w = content_w.min(canvas_w);
            content_h = content_h.min(canvas_h);
        }
    }

    let pad_x = (canvas_w - content_w) / 2;
    let pad_y = (canvas_h - content_h) / 2;
    AdaptedGeometry {
        content_width: content_w,
        content_height: content_h,
        canvas_width: canvas_w,
        canvas_height: canvas_h,
        pad_x,
        pad_y,
        matched_aspect,
    }
}

/// Rewrites a dual-image Set-of-Mark prompt (`image 1` clean base + `image 2` colored guide)
/// into a single-image prompt referencing `image 1` when the chosen model accepts at most 1 image.
pub(super) fn adapt_prompt_for_single_image(prompt: &str) -> String {
    let mut lines_out = Vec::new();
    for line in prompt.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("use image 1 as the clean base image")
            && lower.contains("image 2 only as a visual location guide")
        {
            lines_out.push("Edit image 1 in the specified normalized [ymin, xmin, ymax, xmax] regions (0..1000 scale):".to_owned());
            continue;
        }
        let rewritten = line
            .replace(" boxes in image 2", " regions in image 1")
            .replace(" box in image 2", " region in image 1")
            .replace(" lasso in image 2", " region in image 1")
            .replace(" highlight in image 2", " region in image 1")
            .replace(" in image 2", " in image 1");
        lines_out.push(rewritten);
    }
    lines_out.join("\n")
}

/// Adapts reference `data:image/...` inputs and prompt to `spec` (capping reference count,
/// enforcing `min_input_edge` / `max_input_pixels` / `input_divisor`, and symmetrically
/// padding fixed-aspect models while returning `AdaptedPad` to unpad the edited output).
pub(super) fn adapt_input_references(
    mut images: Vec<String>,
    prompt: &str,
    spec: &ModelInputSpec,
    requires_png: bool,
) -> Result<AdaptedReferences> {
    let mut adapted_prompt = prompt.to_owned();
    if let Some(max_imgs) = spec.max_images.filter(|&n| n > 0)
        && images.len() > max_imgs as usize
    {
        images.truncate(max_imgs as usize);
        if max_imgs == 1 {
            adapted_prompt = adapt_prompt_for_single_image(prompt);
        }
    }

    let mut primary_pad = None;
    let mut primary_aspect = None;
    let mut adapted_urls = Vec::with_capacity(images.len());

    for (idx, url) in images.into_iter().enumerate() {
        let (fitted, geom) = adapt_single_reference(url, spec, requires_png)?;
        if idx == 0
            && let Some(geom) = geom
        {
            primary_aspect = geom.matched_aspect;
            if geom.pad_x > 0 || geom.pad_y > 0 {
                primary_pad = Some(AdaptedPad {
                    u0: f64::from(geom.pad_x) / f64::from(geom.canvas_width),
                    v0: f64::from(geom.pad_y) / f64::from(geom.canvas_height),
                    uw: f64::from(geom.content_width) / f64::from(geom.canvas_width),
                    vh: f64::from(geom.content_height) / f64::from(geom.canvas_height),
                });
            }
        }
        adapted_urls.push(fitted);
    }

    Ok(AdaptedReferences {
        images: adapted_urls,
        prompt: adapted_prompt,
        aspect_ratio: primary_aspect,
        pad: primary_pad,
    })
}

fn adapt_single_reference(
    url: String,
    spec: &ModelInputSpec,
    requires_png: bool,
) -> Result<(String, Option<AdaptedGeometry>)> {
    let Some((mime, encoded)) = url
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
    else {
        return Ok((url, None));
    };
    if !mime.trim().to_ascii_lowercase().starts_with("image/") {
        return Ok((url, None));
    }
    ensure!(
        encoded.len() as u64 <= MAX_FILE.saturating_mul(4).div_ceil(3) + 4,
        "Image file is too large"
    );
    let bytes = STANDARD.decode(encoded.trim())?;
    let is_png = mime.trim().eq_ignore_ascii_case("image/png");

    let within_uri_budget = requires_png || url.len() <= MAX_REFERENCE_DATA_URI_BYTES;

    if within_uri_budget
        && let Some((width, height)) = dimensions(&bytes)
        && safe_dimensions(width, height, MAX_SOURCE_PIXELS)
    {
        let geom = compute_adapted_geometry(width, height, spec);
        if geom.content_width == width
            && geom.content_height == height
            && geom.canvas_width == width
            && geom.canvas_height == height
            && (!requires_png || is_png)
        {
            return Ok((url, Some(geom)));
        }
    }

    let rgba = decode(&bytes, MAX_SOURCE_PIXELS).context("input reference image")?;
    let (width, height) = rgba.dimensions();
    let geom = compute_adapted_geometry(width, height, spec);
    let transparent = !within_uri_budget && has_transparency(&rgba);
    if (within_uri_budget || transparent)
        && geom.content_width == width
        && geom.content_height == height
        && geom.canvas_width == width
        && geom.canvas_height == height
        && (!requires_png || is_png)
    {
        return Ok((url, Some(geom)));
    }

    let resized = if (geom.content_width, geom.content_height) == (width, height) {
        rgba
    } else {
        resize(
            &rgba,
            geom.content_width,
            geom.content_height,
            FilterType::Triangle,
        )
    };

    let canvas =
        if geom.canvas_width == geom.content_width && geom.canvas_height == geom.content_height {
            resized
        } else {
            RgbaImage::from_fn(geom.canvas_width, geom.canvas_height, |x, y| {
                let sx = x.saturating_sub(geom.pad_x).min(geom.content_width - 1);
                let sy = y.saturating_sub(geom.pad_y).min(geom.content_height - 1);
                *resized.get_pixel(sx, sy)
            })
        };

    if requires_png || has_transparency(&canvas) {
        return Ok((tile_url(&canvas)?, Some(geom)));
    }

    let rgb = DynamicImage::ImageRgba8(canvas).into_rgb8();
    let jpeg = encode_jpeg_buffer(
        rgb.as_raw(),
        geom.canvas_width,
        geom.canvas_height,
        JpegInputColor::Rgb,
        None,
    )?;
    let mut encoded_uri = format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg));
    if encoded_uri.len() > MAX_REFERENCE_DATA_URI_BYTES {
        let longest = geom.canvas_width.max(geom.canvas_height);
        for max_side in REFERENCE_FALLBACK_SIDES_PX
            .into_iter()
            .filter(|&side| side < longest)
        {
            let scale = f64::from(max_side) / f64::from(longest);
            let sw = ((f64::from(geom.canvas_width) * scale).round() as u32).max(1);
            let sh = ((f64::from(geom.canvas_height) * scale).round() as u32).max(1);
            let shrunk = resize(&rgb, sw, sh, FilterType::Triangle);
            let shrunk_jpeg =
                encode_jpeg_buffer(shrunk.as_raw(), sw, sh, JpegInputColor::Rgb, None)?;
            encoded_uri = format!("data:image/jpeg;base64,{}", STANDARD.encode(shrunk_jpeg));
            if encoded_uri.len() <= MAX_REFERENCE_DATA_URI_BYTES {
                break;
            }
        }
    }

    Ok((encoded_uri, Some(geom)))
}

impl AdaptedPad {
    pub(super) fn unpad(self, mut made: Made) -> Result<Made> {
        let Ok(decoded) = decode(&made.data, MAX_SOURCE_PIXELS) else {
            return Ok(made);
        };
        let (out_w, out_h) = decoded.dimensions();
        if out_w == 0 || out_h == 0 {
            return Ok(made);
        }
        let x = ((self.u0 * f64::from(out_w)).round() as u32).min(out_w - 1);
        let y = ((self.v0 * f64::from(out_h)).round() as u32).min(out_h - 1);
        let w = ((self.uw * f64::from(out_w)).round() as u32).clamp(1, out_w - x);
        let h = ((self.vh * f64::from(out_h)).round() as u32).clamp(1, out_h - y);
        if x == 0 && y == 0 && w == out_w && h == out_h {
            return Ok(made);
        }
        let cropped = decoded.view(x, y, w, h).to_image();
        made.data = png(&cropped)?;
        made.media_type = "image/png".into();
        Ok(made)
    }
}

/// Scales any `data:image/...;base64,...` reference exceeding `MAX_TILE_PIXELS` (`16,777,216` px)
/// or `MAX_SIDE` (`8192` px) proportionally into bounds so upstream providers never reject
/// high-resolution camera photos, while untouched `<= 16 MP` inputs skip pixel decoding.
pub(super) fn fit_input_references(images: Vec<String>) -> Result<Vec<String>> {
    let default_spec = ModelInputSpec {
        max_images: None,
        max_input_pixels: Some(u64::from(MAX_TILE_PIXELS)),
        min_input_edge: None,
        input_divisor: None,
        resolutions: Vec::new(),
        aspect_ratios: Vec::new(),
        crop_tiers: Vec::new(),
    };
    Ok(adapt_input_references(images, "", &default_spec, false)?.images)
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
    pub max_images: Option<u32>,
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

        if let Some(url) = guide_url
            && model.max_images != Some(1)
        {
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
    polygons: Vec<EditPolygon>,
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

struct FeatherPolygon {
    vertices: Vec<(f32, f32)>,
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
}

impl FeatherPolygon {
    fn alpha_at(&self, x: u32, y: u32, fx: f32, fy: f32, pad: f32, feather: f32) -> f32 {
        if x < self.min_x || x >= self.max_x || y < self.min_y || y >= self.max_y {
            return 0.0;
        }

        let n = self.vertices.len();
        if n < MIN_EDIT_POLYGON_POINTS {
            return 0.0;
        }

        let mut inside = false;
        let mut min_dist_sq = f32::INFINITY;
        let mut j = n - 1;
        for i in 0..n {
            let (ax, ay) = self.vertices[j];
            let (bx, by) = self.vertices[i];
            if (ay > fy) != (by > fy) {
                let x_intersect = ax + (fy - ay) * (bx - ax) / (by - ay);
                if fx < x_intersect {
                    inside = !inside;
                }
            }

            let abx = bx - ax;
            let aby = by - ay;
            let len_sq = abx * abx + aby * aby;
            let d_sq = if len_sq <= 1e-12 {
                let dx = fx - ax;
                let dy = fy - ay;
                dx * dx + dy * dy
            } else {
                let t_seg = (((fx - ax) * abx + (fy - ay) * aby) / len_sq).clamp(0.0, 1.0);
                let dx = fx - (ax + t_seg * abx);
                let dy = fy - (ay + t_seg * aby);
                dx * dx + dy * dy
            };
            if d_sq < min_dist_sq {
                min_dist_sq = d_sq;
            }
            j = i;
        }

        if inside || min_dist_sq <= pad * pad {
            return 1.0;
        }

        let outer = pad + feather;
        if min_dist_sq >= outer * outer {
            return 0.0;
        }

        let dist = min_dist_sq.sqrt() - pad;
        let t = (dist / feather).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

impl LockedBoxes {
    pub(super) fn prepare(
        base_url: &str,
        boxes: Vec<EditBox>,
        polygons: Vec<EditPolygon>,
    ) -> Result<Self> {
        ensure!(
            !boxes.is_empty() || !polygons.is_empty(),
            "LockedBoxes requires edit_boxes or edit_polygons"
        );
        if !boxes.is_empty() {
            validate_edit_boxes(&boxes).map_err(anyhow::Error::msg)?;
        }
        if !polygons.is_empty() {
            validate_edit_polygons(&polygons).map_err(anyhow::Error::msg)?;
        }
        let base_encoding = BaseEncoding::from_data_url(base_url);
        let base = match &base_encoding.raw_jpeg {
            Some(bytes) => decode(bytes, MAX_SOURCE_PIXELS).context("image 1")?,
            None => picture(base_url, MAX_SOURCE_PIXELS).context("image 1")?,
        };
        Ok(Self {
            base,
            base_encoding,
            boxes,
            polygons,
        })
    }

    pub(super) fn composite(
        mut self,
        mut made: Made,
        requested: Option<ImageOutputFormat>,
    ) -> Result<Made> {
        let (width, height) = self.base.dimensions();
        let edited_raw = decode(&made.data, MAX_SOURCE_PIXELS).context("Invalid edited image")?;
        ensure!(
            edited_raw.width() > 0 && edited_raw.height() > 0,
            "Invalid edited image dimensions"
        );
        let same_dims = edited_raw.dimensions() == (width, height);
        let edited_pixel = |x: u32, y: u32| -> image::Rgba<u8> {
            if same_dims {
                return *edited_raw.get_pixel(x, y);
            }
            let u = (x as f32 + 0.5) / width as f32;
            let v = (y as f32 + 0.5) / height as f32;
            sample_bilinear(&edited_raw, u, v).unwrap_or_else(|| {
                let sx = ((u64::from(x) * u64::from(edited_raw.width())) / u64::from(width))
                    .min(u64::from(edited_raw.width() - 1)) as u32;
                let sy = ((u64::from(y) * u64::from(edited_raw.height())) / u64::from(height))
                    .min(u64::from(edited_raw.height() - 1)) as u32;
                *edited_raw.get_pixel(sx, sy)
            })
        };

        let max_dim = width.max(height) as f32;
        let pad = (max_dim * 0.025).max(8.0);
        let feather = (max_dim * 0.035).max(12.0);
        let outer = pad + feather;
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

        let polygons: Vec<FeatherPolygon> = self
            .polygons
            .iter()
            .map(|poly| {
                let mut poly_min_x = f32::INFINITY;
                let mut poly_max_x = f32::NEG_INFINITY;
                let mut poly_min_y = f32::INFINITY;
                let mut poly_max_y = f32::NEG_INFINITY;
                let vertices: Vec<(f32, f32)> = poly
                    .points
                    .iter()
                    .map(|pt| {
                        let px = (f32::from(pt.x) / scale) * (width as f32);
                        let py = (f32::from(pt.y) / scale) * (height as f32);
                        poly_min_x = poly_min_x.min(px);
                        poly_max_x = poly_max_x.max(px);
                        poly_min_y = poly_min_y.min(py);
                        poly_max_y = poly_max_y.max(py);
                        (px, py)
                    })
                    .collect();
                FeatherPolygon {
                    vertices,
                    min_x: (poly_min_x - outer).floor().max(0.0) as u32,
                    min_y: (poly_min_y - outer).floor().max(0.0) as u32,
                    max_x: ((poly_max_x + outer).ceil().max(0.0) as u32).min(width),
                    max_y: ((poly_max_y + outer).ceil().max(0.0) as u32).min(height),
                }
            })
            .collect();

        let union_min_x = regions
            .iter()
            .map(|r| r.min_x)
            .chain(polygons.iter().map(|p| p.min_x))
            .min()
            .unwrap_or(0);
        let union_min_y = regions
            .iter()
            .map(|r| r.min_y)
            .chain(polygons.iter().map(|p| p.min_y))
            .min()
            .unwrap_or(0);
        let union_max_x = regions
            .iter()
            .map(|r| r.max_x)
            .chain(polygons.iter().map(|p| p.max_x))
            .max()
            .unwrap_or(0);
        let union_max_y = regions
            .iter()
            .map(|r| r.max_y)
            .chain(polygons.iter().map(|p| p.max_y))
            .max()
            .unwrap_or(0);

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
            for poly in &polygons {
                let poly_alpha = poly.alpha_at(x, y, fx, fy, pad, feather);
                if poly_alpha >= 1.0 {
                    return 1.0;
                }
                alpha = alpha.max(poly_alpha);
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
                    let ed = edited_pixel(x, y);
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
                let ed = edited_pixel(x, y);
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

pub(crate) const MAX_EXPAND_PADDING: u16 = 2000;

/// Normalized `0..=2000` expansion margins (in thousandths of base width and height).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ExpandPadding {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

impl From<crate::protocol::ImageExpandPadding> for ExpandPadding {
    fn from(padding: crate::protocol::ImageExpandPadding) -> Self {
        Self {
            top: padding.top,
            right: padding.right,
            bottom: padding.bottom,
            left: padding.left,
        }
    }
}

pub(crate) fn validate_expand_padding(
    padding: ExpandPadding,
    crop_edit: bool,
) -> Result<(), &'static str> {
    if crop_edit {
        return Err("expand_padding cannot be combined with crop_edit.");
    }

    if padding.top == 0 && padding.right == 0 && padding.bottom == 0 && padding.left == 0 {
        return Err("expand_padding requires at least one margin greater than 0.");
    }

    if padding.top > MAX_EXPAND_PADDING
        || padding.right > MAX_EXPAND_PADDING
        || padding.bottom > MAX_EXPAND_PADDING
        || padding.left > MAX_EXPAND_PADDING
    {
        return Err(
            "expand_padding margins must each be at most 2000 (200% of base width or height).",
        );
    }

    Ok(())
}

fn mirror_coord(idx: i64, len: u32) -> u32 {
    if len <= 1 {
        return 0;
    }

    let period = 2 * (i64::from(len) - 1);
    let wrapped = idx.rem_euclid(period);
    let pos = if wrapped < i64::from(len) {
        wrapped
    } else {
        period - wrapped
    };
    pos as u32
}

/// Separable O(W*H) running-sum box blur across all RGBA channels.
fn box_blur_rgba(src: &RgbaImage, radius: u32) -> RgbaImage {
    let (width, height) = src.dimensions();
    if radius == 0 || width == 0 || height == 0 {
        return src.clone();
    }

    let r = i64::from(radius);
    let diam = 2 * radius + 1;
    let max_x = i64::from(width) - 1;
    let max_y = i64::from(height) - 1;
    let mut horiz = RgbaImage::new(width, height);

    for y in 0..height {
        let mut sum = [0u32; 4];
        for k in -r..=r {
            let sx = k.clamp(0, max_x) as u32;
            let px = src.get_pixel(sx, y).0;
            for c in 0..4 {
                sum[c] += u32::from(px[c]);
            }
        }

        for x in 0..width {
            horiz.put_pixel(
                x,
                y,
                image::Rgba([
                    ((sum[0] + diam / 2) / diam) as u8,
                    ((sum[1] + diam / 2) / diam) as u8,
                    ((sum[2] + diam / 2) / diam) as u8,
                    ((sum[3] + diam / 2) / diam) as u8,
                ]),
            );
            let out_x = (i64::from(x) - r).clamp(0, max_x) as u32;
            let in_x = (i64::from(x) + r + 1).clamp(0, max_x) as u32;
            let out_px = src.get_pixel(out_x, y).0;
            let in_px = src.get_pixel(in_x, y).0;
            for c in 0..4 {
                sum[c] = sum[c] + u32::from(in_px[c]) - u32::from(out_px[c]);
            }
        }
    }

    let mut vert = RgbaImage::new(width, height);
    for x in 0..width {
        let mut sum = [0u32; 4];
        for k in -r..=r {
            let sy = k.clamp(0, max_y) as u32;
            let px = horiz.get_pixel(x, sy).0;
            for c in 0..4 {
                sum[c] += u32::from(px[c]);
            }
        }

        for y in 0..height {
            vert.put_pixel(
                x,
                y,
                image::Rgba([
                    ((sum[0] + diam / 2) / diam) as u8,
                    ((sum[1] + diam / 2) / diam) as u8,
                    ((sum[2] + diam / 2) / diam) as u8,
                    ((sum[3] + diam / 2) / diam) as u8,
                ]),
            );
            let out_y = (i64::from(y) - r).clamp(0, max_y) as u32;
            let in_y = (i64::from(y) + r + 1).clamp(0, max_y) as u32;
            let out_px = horiz.get_pixel(x, out_y).0;
            let in_px = horiz.get_pixel(x, in_y).0;
            for c in 0..4 {
                sum[c] = sum[c] + u32::from(in_px[c]) - u32::from(out_px[c]);
            }
        }
    }

    vert
}

fn build_seeded_expand_canvas(
    inner: &RgbaImage,
    pad_top: u32,
    pad_right: u32,
    pad_bottom: u32,
    pad_left: u32,
) -> RgbaImage {
    let (inner_w, inner_h) = inner.dimensions();
    let out_w = inner_w + pad_left + pad_right;
    let out_h = inner_h + pad_top + pad_bottom;

    let (work_inner, pt, pr, pb, pl);
    let owned_inner;
    if u64::from(out_w) * u64::from(out_h) > u64::from(MAX_TILE_PIXELS) {
        let scale = (f64::from(MAX_TILE_PIXELS) / (f64::from(out_w) * f64::from(out_h))).sqrt();
        let scale_pad = |p: u32| -> u32 {
            if p == 0 {
                0
            } else {
                ((f64::from(p) * scale).floor() as u32).max(1)
            }
        };
        pt = scale_pad(pad_top);
        pr = scale_pad(pad_right);
        pb = scale_pad(pad_bottom);
        pl = scale_pad(pad_left);
        let iw = ((f64::from(inner_w) * scale).floor() as u32).max(1);
        let ih = ((f64::from(inner_h) * scale).floor() as u32).max(1);
        owned_inner = resize(inner, iw, ih, FilterType::Triangle);
        work_inner = &owned_inner;
    } else {
        pt = pad_top;
        pr = pad_right;
        pb = pad_bottom;
        pl = pad_left;
        work_inner = inner;
    }

    let (iw, ih) = work_inner.dimensions();
    let sw = iw + pl + pr;
    let sh = ih + pt + pb;
    let mut seeded = RgbaImage::from_fn(sw, sh, |x, y| {
        let mx = mirror_coord(i64::from(x) - i64::from(pl), iw);
        let my = mirror_coord(i64::from(y) - i64::from(pt), ih);
        *work_inner.get_pixel(mx, my)
    });

    let radius = ((iw.min(ih) as f32 * 0.06).round() as u32).clamp(4, 48);
    let pass1 = box_blur_rgba(&seeded, radius);
    let blurred = box_blur_rgba(&pass1, radius);
    let ramp = (radius as f32 * 1.5).max(6.0);

    for y in 0..sh {
        for x in 0..sw {
            if x >= pl && x < pl + iw && y >= pt && y < pt + ih {
                continue;
            }

            let dx = if x < pl {
                (pl - x) as f32
            } else if x >= pl + iw {
                (x - (pl + iw) + 1) as f32
            } else {
                0.0
            };
            let dy = if y < pt {
                (pt - y) as f32
            } else if y >= pt + ih {
                (y - (pt + ih) + 1) as f32
            } else {
                0.0
            };
            let mix = (0.4 + 0.6 * (dx.hypot(dy) / ramp).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let orig_px = seeded.get_pixel_mut(x, y);
            let blur_px = blurred.get_pixel(x, y);
            for c in 0..4 {
                let a = f32::from(orig_px.0[c]);
                let b = f32::from(blur_px.0[c]);
                orig_px.0[c] = (a + (b - a) * mix).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    seeded
}

/// Outpaint canvas compositor (`Expand` scope): builds a mirror-reflected, softly box-blurred
/// seeded canvas for the edit model and locks the exact unmodified interior pixels on return,
/// feathering inward only along expanded edges (`pad_* > 0`).
pub(super) struct ExpandedCanvas {
    inner: RgbaImage,
    base_encoding: BaseEncoding,
    unscaled: bool,
    out_w: u32,
    out_h: u32,
    pad_top: u32,
    pad_right: u32,
    pad_bottom: u32,
    pad_left: u32,
}

impl ExpandedCanvas {
    pub(super) fn prepare(
        images: Vec<String>,
        padding: ExpandPadding,
        prompt: &str,
        spec: &ModelInputSpec,
        requires_png: bool,
    ) -> Result<(AdaptedReferences, Self)> {
        validate_expand_padding(padding, false).map_err(anyhow::Error::msg)?;
        let mut iter = images.into_iter();
        let base_url = iter.next().context("Missing base picture")?;
        let extra_refs: Vec<String> = iter.collect();
        let base_encoding = BaseEncoding::from_data_url(&base_url);
        let base = match &base_encoding.raw_jpeg {
            Some(bytes) => decode(bytes, MAX_SOURCE_PIXELS).context("image 1")?,
            None => picture(&base_url, MAX_SOURCE_PIXELS).context("image 1")?,
        };
        drop(base_url);

        let (base_w, base_h) = base.dimensions();
        let margin_px = |side: u32, permille: u16| -> u64 {
            if permille == 0 {
                0
            } else {
                ((u64::from(side) * u64::from(permille) + 500) / 1000).max(1)
            }
        };
        let raw_top = margin_px(base_h, padding.top);
        let raw_right = margin_px(base_w, padding.right);
        let raw_bottom = margin_px(base_h, padding.bottom);
        let raw_left = margin_px(base_w, padding.left);
        let raw_out_w = u64::from(base_w) + raw_left + raw_right;
        let raw_out_h = u64::from(base_h) + raw_top + raw_bottom;

        let (inner, unscaled, pad_top, pad_right, pad_bottom, pad_left, out_w, out_h) = if raw_out_w
            <= u64::from(MAX_SIDE)
            && raw_out_h <= u64::from(MAX_SIDE)
            && raw_out_w * raw_out_h <= u64::from(MAX_SOURCE_PIXELS)
        {
            (
                base,
                true,
                raw_top as u32,
                raw_right as u32,
                raw_bottom as u32,
                raw_left as u32,
                raw_out_w as u32,
                raw_out_h as u32,
            )
        } else {
            let side_scale = f64::from(MAX_SIDE) / (raw_out_w.max(raw_out_h) as f64);
            let area_scale =
                (f64::from(MAX_SOURCE_PIXELS) / ((raw_out_w * raw_out_h) as f64)).sqrt();
            let scale = side_scale.min(area_scale).min(1.0);
            let scale_pad = |raw: u64| -> u32 {
                if raw == 0 {
                    0
                } else {
                    ((raw as f64 * scale).floor() as u32).max(1)
                }
            };
            let pt = scale_pad(raw_top);
            let pr = scale_pad(raw_right);
            let pb = scale_pad(raw_bottom);
            let pl = scale_pad(raw_left);
            let max_iw = MAX_SIDE.saturating_sub(pl + pr).max(1);
            let max_ih = MAX_SIDE.saturating_sub(pt + pb).max(1);
            let mut iw = ((f64::from(base_w) * scale).floor() as u32).clamp(1, max_iw);
            let mut ih = ((f64::from(base_h) * scale).floor() as u32).clamp(1, max_ih);
            while u64::from(iw + pl + pr) * u64::from(ih + pt + pb) > u64::from(MAX_SOURCE_PIXELS) {
                if iw >= ih && iw > 1 {
                    iw -= 1;
                } else if ih > 1 {
                    ih -= 1;
                } else {
                    break;
                }
            }

            let resized_inner = resize(&base, iw, ih, FilterType::Lanczos3);
            (
                resized_inner,
                false,
                pt,
                pr,
                pb,
                pl,
                iw + pl + pr,
                ih + pt + pb,
            )
        };

        let seeded = build_seeded_expand_canvas(&inner, pad_top, pad_right, pad_bottom, pad_left);
        let seeded_url = tile_url(&seeded)?;
        let mut refs = Vec::with_capacity(1 + extra_refs.len());
        refs.push(seeded_url);
        refs.extend(extra_refs);

        let (inner_w, inner_h) = inner.dimensions();
        let iy0 = ((u64::from(pad_top) * 1000 + u64::from(out_h) / 2) / u64::from(out_h)) as u16;
        let ix0 = ((u64::from(pad_left) * 1000 + u64::from(out_w) / 2) / u64::from(out_w)) as u16;
        let iy1 = ((u64::from(pad_top + inner_h) * 1000 + u64::from(out_h) / 2) / u64::from(out_h))
            .min(1000) as u16;
        let ix1 = ((u64::from(pad_left + inner_w) * 1000 + u64::from(out_w) / 2) / u64::from(out_w))
            .min(1000) as u16;

        let mut sides = Vec::new();
        if padding.top > 0 {
            sides.push("top");
        }
        if padding.right > 0 {
            sides.push("right");
        }
        if padding.bottom > 0 {
            sides.push("bottom");
        }
        if padding.left > 0 {
            sides.push("left");
        }
        let sides_list = sides.join(", ");
        let trimmed = prompt.trim();
        let augmented_prompt = format!(
            "Outpaint image 1 by replacing the soft blurred outer margins on the {sides_list} (outside [{iy0}, {ix0}, {iy1}, {ix1}] on a 0..1000 scale) with sharp, continuous scene detail matching the perspective, lighting, colors, and textures of the central photo. Do not add picture frames, borders, or visible seams. {trimmed}\nKeep the interior region [{iy0}, {ix0}, {iy1}, {ix1}] aligned and consistent with image 1."
        );

        let adapted = adapt_input_references(refs, &augmented_prompt, spec, requires_png)?;
        Ok((
            adapted,
            Self {
                inner,
                base_encoding,
                unscaled,
                out_w,
                out_h,
                pad_top,
                pad_right,
                pad_bottom,
                pad_left,
            },
        ))
    }

    pub(super) fn composite(
        self,
        mut made: Made,
        requested: Option<ImageOutputFormat>,
    ) -> Result<Made> {
        ensure!(
            safe_dimensions(self.out_w, self.out_h, MAX_SOURCE_PIXELS),
            "Expanded canvas dimensions exceed safety limits"
        );
        let generated_raw =
            decode(&made.data, MAX_SOURCE_PIXELS).context("Invalid outpainted image")?;
        ensure!(
            generated_raw.width() > 0 && generated_raw.height() > 0,
            "Invalid outpainted image dimensions"
        );
        let mut out_canvas = if generated_raw.dimensions() == (self.out_w, self.out_h) {
            generated_raw
        } else {
            resize(&generated_raw, self.out_w, self.out_h, FilterType::Lanczos3)
        };

        let (inner_w, inner_h) = self.inner.dimensions();
        let base_feather = ((inner_w.min(inner_h) as f32) * 0.03).clamp(2.0, 32.0);
        let edge_feather = |pad: u32, span: u32| -> f32 {
            if pad == 0 || span <= 2 {
                0.0
            } else {
                base_feather.min(pad as f32).min(span as f32 * 0.25)
            }
        };
        let f_top = edge_feather(self.pad_top, inner_h);
        let f_right = edge_feather(self.pad_right, inner_w);
        let f_bottom = edge_feather(self.pad_bottom, inner_h);
        let f_left = edge_feather(self.pad_left, inner_w);

        let smoothstep = |dist: f32, width: f32| -> f32 {
            if width <= 0.0 || dist >= width {
                1.0
            } else if dist <= 0.0 {
                0.0
            } else {
                let t = dist / width;
                t * t * (3.0 - 2.0 * t)
            }
        };
        let orig_weight_at = |ix: u32, iy: u32| -> f32 {
            let wl = smoothstep(ix as f32 + 0.5, f_left);
            let wr = smoothstep((inner_w - 1 - ix) as f32 + 0.5, f_right);
            let wt = smoothstep(iy as f32 + 0.5, f_top);
            let wb = smoothstep((inner_h - 1 - iy) as f32 + 0.5, f_bottom);
            wl * wr * wt * wb
        };

        let target = target_format(&self.base_encoding, requested);
        if target == BaseFormat::Jpeg
            && self.unscaled
            && self.base_encoding.can_splice_native_ycbcr(inner_w, inner_h)
            && let Some(raw_jpeg) = &self.base_encoding.raw_jpeg
            && let Some(profile) = &self.base_encoding.jpeg_profile
            && let Ok(orig_ycbcr) = decode_native_ycbcr(raw_jpeg, inner_w, inner_h)
        {
            let mut out_ycbcr = vec![0u8; self.out_w as usize * self.out_h as usize * 3];
            for y in 0..self.out_h {
                let row_off = y as usize * self.out_w as usize * 3;
                for x in 0..self.out_w {
                    let px = out_canvas.get_pixel(x, y).0;
                    let (cy, cb, cr) = rgb_to_ycbcr(px[0], px[1], px[2]);
                    let idx = row_off + x as usize * 3;
                    out_ycbcr[idx] = cy;
                    out_ycbcr[idx + 1] = cb;
                    out_ycbcr[idx + 2] = cr;
                }
            }

            let out_stride = self.out_w as usize * 3;
            let in_stride = inner_w as usize * 3;
            for iy in 0..inner_h {
                let out_row = (self.pad_top + iy) as usize * out_stride;
                let in_row = iy as usize * in_stride;
                for ix in 0..inner_w {
                    let w_orig = orig_weight_at(ix, iy);
                    if w_orig <= 0.0 {
                        continue;
                    }

                    let out_idx = out_row + (self.pad_left + ix) as usize * 3;
                    let in_idx = in_row + ix as usize * 3;
                    if w_orig >= 1.0 {
                        out_ycbcr[out_idx] = orig_ycbcr[in_idx];
                        out_ycbcr[out_idx + 1] = orig_ycbcr[in_idx + 1];
                        out_ycbcr[out_idx + 2] = orig_ycbcr[in_idx + 2];
                    } else {
                        for slot in 0..3 {
                            let g = f32::from(out_ycbcr[out_idx + slot]);
                            let o = f32::from(orig_ycbcr[in_idx + slot]);
                            out_ycbcr[out_idx + slot] =
                                (g + (o - g) * w_orig).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }

            made.data = encode_jpeg_buffer(
                &out_ycbcr,
                self.out_w,
                self.out_h,
                JpegInputColor::Ycbcr,
                Some(profile),
            )?;
            made.media_type = "image/jpeg".into();
            return Ok(made);
        }

        for iy in 0..inner_h {
            for ix in 0..inner_w {
                let w_orig = orig_weight_at(ix, iy);
                if w_orig <= 0.0 {
                    continue;
                }

                let orig_px = *self.inner.get_pixel(ix, iy);
                let out_px = out_canvas.get_pixel_mut(self.pad_left + ix, self.pad_top + iy);
                if w_orig >= 1.0 {
                    *out_px = orig_px;
                } else {
                    for ch in 0..4 {
                        let g = f32::from(out_px.0[ch]);
                        let o = f32::from(orig_px.0[ch]);
                        out_px.0[ch] = (g + (o - g) * w_orig).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }

        let (media_type, data) = encode_rgba(out_canvas, &self.base_encoding, requested)?;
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
    if matches!(size, "512" | "0.5K" | "1K" | "2K" | "4K" | "512px") {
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

const ZOOM_FALLBACK_SIDES_PX: [u32; 7] = [1600, 1280, 1024, 800, 640, 480, 320];
const JPEG_URI_PREFIX_BYTES: usize = "data:image/jpeg;base64,".len();

pub(super) struct ZoomCrop {
    pub part: ContentPart,
    pub rect: Rect,
    pub full_width: u32,
    pub full_height: u32,
}

fn decode_url_bytes(url: &str) -> Result<Vec<u8>> {
    ensure!(url.starts_with("data:image/"), "Expected an attached image");
    let (_, encoded) = url
        .split_once(";base64,")
        .context("Expected an attached image")?;
    ensure!(
        encoded.len() as u64 <= MAX_FILE.saturating_mul(4).div_ceil(3) + 4,
        "Image file is too large"
    );
    let data = STANDARD.decode(encoded.trim())?;
    ensure!(data.len() as u64 <= MAX_FILE, "Image file is too large");
    Ok(data)
}

fn swaps_orientation_axes(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

fn encode_bounded_jpeg_part(patch: &DynamicImage, icc: Option<&[u8]>) -> Option<ContentPart> {
    let longest = patch.width().max(patch.height());
    let first = longest.min(PICTURE_SIDE);
    let fits = |jpeg_len: usize| {
        JPEG_URI_PREFIX_BYTES.saturating_add(jpeg_len.div_ceil(3).saturating_mul(4))
            <= MAX_IMAGE_BYTES
    };

    for side in
        std::iter::once(first).chain(ZOOM_FALLBACK_SIDES_PX.into_iter().filter(|&s| s < first))
    {
        let sized = if side == longest {
            Cow::Borrowed(patch)
        } else {
            Cow::Owned(patch.resize(side, side, FilterType::Triangle))
        };

        if let Some(profile) = icc
            && let Some(bytes) = encode_preview_jpeg(&sized, Some(profile.to_vec()))
            && fits(bytes.len())
        {
            return Some(ContentPart::Image {
                media_type: "image/jpeg".to_owned(),
                data: STANDARD.encode(bytes),
            });
        }

        if let Some(bytes) = encode_preview_jpeg(&sized, None)
            && fits(bytes.len())
        {
            return Some(ContentPart::Image {
                media_type: "image/jpeg".to_owned(),
                data: STANDARD.encode(bytes),
            });
        }
    }

    None
}

/// Fallback full-picture preview encoder for images up to `MAX_SOURCE_PIXELS` (`64 MP`).
pub(super) fn preview_part(url: &str) -> Option<ContentPart> {
    let data = decode_url_bytes(url).ok()?;
    let mut reader = ImageReader::new(Cursor::new(&data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (raw_w, raw_h) = decoder.dimensions();
    if !safe_dimensions(raw_w, raw_h, MAX_SOURCE_PIXELS) {
        return None;
    }

    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = if decoder.color_type().has_color() {
        decoder.icc_profile().ok().flatten()
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let rgb = DynamicImage::ImageRgb8(opaque(image));
    encode_bounded_jpeg_part(&rgb, icc.as_deref())
}

/// Decodes the upright full-resolution picture once (matching `Crop` orientation identically)
/// and extracts JPEG `ContentPart` crops for each requested normalized `0..=1000` window.
/// Skips pixel decoding and returns an empty list when the upright longest side is below
/// `min_longest_side_px`.
pub(super) fn prepare_zoom_crops(
    url: &str,
    windows: &[(usize, EditBox)],
    min_longest_side_px: u32,
) -> Result<Vec<(usize, ZoomCrop)>> {
    if windows.is_empty() {
        return Ok(Vec::new());
    }

    let data = decode_url_bytes(url)?;
    let mut reader = ImageReader::new(Cursor::new(&data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (raw_w, raw_h) = decoder.dimensions();
    ensure!(
        safe_dimensions(raw_w, raw_h, MAX_SOURCE_PIXELS),
        "Image is too large for zoom inspection"
    );

    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (upright_w, upright_h) = if swaps_orientation_axes(orientation) {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };
    if upright_w.max(upright_h) < min_longest_side_px {
        return Ok(Vec::new());
    }

    let icc = if decoder.color_type().has_color() {
        decoder.icc_profile().ok().flatten()
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let rgb = DynamicImage::ImageRgb8(opaque(image));
    let (full_width, full_height) = (rgb.width(), rgb.height());
    if full_width.max(full_height) < min_longest_side_px {
        return Ok(Vec::new());
    }

    let mut crops = Vec::with_capacity(windows.len());
    for &(index, window) in windows {
        let Ok(rect) = region(window, full_width, full_height) else {
            continue;
        };
        let patch = rgb.crop_imm(rect.x, rect.y, rect.width, rect.height);
        if let Some(part) = encode_bounded_jpeg_part(&patch, icc.as_deref()) {
            crops.push((
                index,
                ZoomCrop {
                    part,
                    rect,
                    full_width,
                    full_height,
                },
            ));
        }
    }

    Ok(crops)
}

fn picture(url: &str, max_pixels: u32) -> Result<RgbaImage> {
    decode(&decode_url_bytes(url)?, max_pixels)
}

fn decode(data: &[u8], max_pixels: u32) -> Result<RgbaImage> {
    ensure!(data.len() as u64 <= MAX_FILE, "Image file is too large");
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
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

const GUIDE_RED: image::Rgba<u8> = image::Rgba([0xff, 0x3b, 0x30, 0xff]);

/// Renders crisp `#ff3b30` red outlines for `boxes` and `polygons` onto a PNG data-URL copy
/// of `base_data_url` (`image 2`) for Set-of-Mark visual grounding.
pub(crate) fn render_server_guide_overlay(
    base_data_url: &str,
    boxes: &[EditBox],
    polygons: &[EditPolygon],
) -> Result<String> {
    ensure!(
        !boxes.is_empty() || !polygons.is_empty(),
        "guide overlay requires edit_boxes or edit_polygons"
    );
    if !boxes.is_empty() {
        validate_edit_boxes(boxes).map_err(anyhow::Error::msg)?;
    }
    if !polygons.is_empty() {
        validate_edit_polygons(polygons).map_err(anyhow::Error::msg)?;
    }

    let decoded = picture(base_data_url, MAX_SOURCE_PIXELS).context("image 1")?;
    let (orig_w, orig_h) = decoded.dimensions();
    let mut guide = if u64::from(orig_w) * u64::from(orig_h) > u64::from(MAX_TILE_PIXELS) {
        let safe_budget = f64::from(MAX_TILE_PIXELS.saturating_sub(8192));
        let scale = (safe_budget / (f64::from(orig_w) * f64::from(orig_h))).sqrt();
        let gw = ((f64::from(orig_w) * scale).round() as u32).clamp(1, MAX_SIDE);
        let gh = ((f64::from(orig_h) * scale).round() as u32).clamp(1, MAX_SIDE);
        resize(&decoded, gw, gh, FilterType::Triangle)
    } else {
        decoded
    };

    let (width, height) = guide.dimensions();
    let max_dim = width.max(height);
    let stroke = if max_dim >= 600 {
        ((max_dim as f32 * 0.0035).round() as u32).clamp(3, 16)
    } else {
        2
    };
    let scale = u64::from(EDIT_BOX_SCALE);

    for bounds in boxes {
        let x0 = ((u64::from(bounds.xmin) * u64::from(width)) / scale)
            .min(u64::from(width.saturating_sub(1))) as u32;
        let y0 = ((u64::from(bounds.ymin) * u64::from(height)) / scale)
            .min(u64::from(height.saturating_sub(1))) as u32;
        let x1 = ((u64::from(bounds.xmax) * u64::from(width)).div_ceil(scale) as u32)
            .clamp(x0 + 1, width);
        let y1 = ((u64::from(bounds.ymax) * u64::from(height)).div_ceil(scale) as u32)
            .clamp(y0 + 1, height);

        let top_end = (y0 + stroke).min(y1);
        let bottom_start = y1.saturating_sub(stroke).max(y0);
        let left_end = (x0 + stroke).min(x1);
        let right_start = x1.saturating_sub(stroke).max(x0);

        for y in y0..top_end {
            for x in x0..x1 {
                guide.put_pixel(x, y, GUIDE_RED);
            }
        }
        for y in bottom_start..y1 {
            for x in x0..x1 {
                guide.put_pixel(x, y, GUIDE_RED);
            }
        }
        for y in top_end..bottom_start {
            for x in x0..left_end {
                guide.put_pixel(x, y, GUIDE_RED);
            }
            for x in right_start..x1 {
                guide.put_pixel(x, y, GUIDE_RED);
            }
        }
    }

    let radius = (stroke as f32 * 0.5).max(1.0);
    let radius_sq = radius * radius;
    let fscale = f32::from(EDIT_BOX_SCALE);

    for polygon in polygons {
        let n = polygon.points.len();
        if n < MIN_EDIT_POLYGON_POINTS {
            continue;
        }
        let vertices: Vec<(f32, f32)> = polygon
            .points
            .iter()
            .map(|pt| {
                (
                    (f32::from(pt.x) / fscale) * (width as f32),
                    (f32::from(pt.y) / fscale) * (height as f32),
                )
            })
            .collect();

        let mut j = n - 1;
        for i in 0..n {
            let (ax, ay) = vertices[j];
            let (bx, by) = vertices[i];
            let min_x = (ax.min(bx) - radius).floor().max(0.0) as u32;
            let max_x = ((ax.max(bx) + radius).ceil().max(0.0) as u32).min(width);
            let min_y = (ay.min(by) - radius).floor().max(0.0) as u32;
            let max_y = ((ay.max(by) + radius).ceil().max(0.0) as u32).min(height);
            let abx = bx - ax;
            let aby = by - ay;
            let len_sq = abx * abx + aby * aby;

            for y in min_y..max_y {
                let fy = y as f32 + 0.5;
                for x in min_x..max_x {
                    let fx = x as f32 + 0.5;
                    let d_sq = if len_sq <= 1e-12 {
                        let dx = fx - ax;
                        let dy = fy - ay;
                        dx * dx + dy * dy
                    } else {
                        let t = (((fx - ax) * abx + (fy - ay) * aby) / len_sq).clamp(0.0, 1.0);
                        let dx = fx - (ax + t * abx);
                        let dy = fy - (ay + t * aby);
                        dx * dx + dy * dy
                    };
                    if d_sq <= radius_sq {
                        guide.put_pixel(x, y, GUIDE_RED);
                    }
                }
            }
            j = i;
        }
    }

    if has_transparency(&guide) {
        return tile_url(&guide);
    }

    let rgb = DynamicImage::ImageRgba8(guide).into_rgb8();
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png_rgb(&rgb)?)
    ))
}

/// Wraps an edit prompt in a Set-of-Mark grounding instruction referencing `image 1` (clean base)
/// and `image 2` (server-rendered red guide overlay) when the caller did not already refer to `image 2`.
pub(super) fn wrap_server_guide_prompt(
    prompt: &str,
    boxes: &[EditBox],
    polygons: &[EditPolygon],
    crop_edit: bool,
    single_image_only: bool,
) -> String {
    let trimmed = prompt.trim();
    if (boxes.is_empty() && polygons.is_empty()) || trimmed.to_ascii_lowercase().contains("image 2")
    {
        return trimmed.to_owned();
    }

    if crop_edit {
        if single_image_only {
            return trimmed.to_owned();
        }
        return format!(
            "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights; do not copy or draw any red box outline in the output.\n- Inside the red box in image 2: {trimmed}\nKeep everything outside the marked regions identical to image 1."
        );
    }

    let target_line = if !boxes.is_empty() && polygons.is_empty() {
        if boxes.len() == 1 {
            let b = boxes[0];
            format!(
                "- Inside the red box in image 2 [{}, {}, {}, {}]: {trimmed}",
                b.ymin, b.xmin, b.ymax, b.xmax
            )
        } else {
            let coords = boxes
                .iter()
                .map(|b| format!("[{}, {}, {}, {}]", b.ymin, b.xmin, b.ymax, b.xmax))
                .collect::<Vec<_>>()
                .join(", ");
            format!("- Inside the red boxes in image 2 ({coords}): {trimmed}")
        }
    } else if boxes.is_empty() {
        format!("- Inside the red lasso in image 2: {trimmed}")
    } else {
        let coords = boxes
            .iter()
            .map(|b| format!("[{}, {}, {}, {}]", b.ymin, b.xmin, b.ymax, b.xmax))
            .collect::<Vec<_>>()
            .join(", ");
        format!("- Inside the red box and lasso in image 2 ({coords}): {trimmed}")
    };

    let dual = format!(
        "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights; do not copy or draw any red guide outlines in the output.\n{target_line}\nKeep everything outside the marked regions identical to image 1."
    );
    if single_image_only {
        adapt_prompt_for_single_image(&dual)
    } else {
        dual
    }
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
    let is_dalle2 = is_openai_provider(&model.provider)
        && model.model.to_ascii_lowercase().contains("dall-e-2");
    let norm_params = normalize_model_parameters(model.parameters.as_ref(), is_dalle2);
    let choose = |minimum| {
        ImageEditProfile::context_tile_side(
            &model.provider,
            &model.model,
            norm_params.as_ref(),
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
