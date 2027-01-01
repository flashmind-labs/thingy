//! Images attached to a user message, described once by a vision model for models and turns that cannot see them.

use crate::{
    agent::attachments,
    app::Sight,
    apps::kept::{jpeg, opaque},
    protocol::{LiveSource, Upload},
    tools::image_mime,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use flashmind::{
    core::{Conversation, EntryKind},
    types::{
        CompletionRequest, ContentPart, LlmProvider, Message, Model, ReasoningLevel,
        SamplingParams, StreamEvent,
    },
};
use futures::{StreamExt, future::join_all};
use image::{
    DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, imageops::FilterType,
    metadata::Orientation,
};
use imagesize::ImageType;
use serde::Deserialize;
use std::{
    borrow::Cow,
    io::Cursor,
    sync::{Arc, LazyLock},
};
use tokio::sync::Semaphore;

/// Most images one message may carry.
pub const MAX_IMAGES: usize = 8;
/// Largest data URI shown to a model or accepted per live frame.
pub const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Largest combined data URI length accepted across all images in one message.
pub const MAX_IMAGES_URI_BYTES: usize = 16 * 1024 * 1024;
/// Longest side accepted for an attached image, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 8192;
/// Most pixels accepted in one attached image (32 Mi pixels).
pub const MAX_IMAGE_PIXELS: u64 = 32 * 1024 * 1024;
/// The longest side of a picture shown to the model.
pub(crate) const PICTURE_SIDE: u32 = 2048;

const SMALLER_SIDES: [u32; 7] = [1600, 1280, 1024, 800, 640, 480, 320];
const JPEG_DATA_URI_PREFIX_BYTES: usize = "data:image/jpeg;base64,".len();
/// Enough for a 32 Mi-pixel 16-bit RGBA decode buffer (`32 Mi * 8` bytes).
const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum concurrent full-resolution image decode, resize or composite tasks on the server.
const MAX_CONCURRENT_IMAGE_WORK: usize = 4;

static IMAGE_WORK_SEMAPHORE: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(MAX_CONCURRENT_IMAGE_WORK));

/// Runs blocking image decode, preview or composite work under [`IMAGE_WORK_SEMAPHORE`] so
/// parallel tool calls and sub-agents cannot spike RSS with unbounded full-resolution buffers.
pub(crate) async fn run_image_work<F, R>(work: F) -> std::result::Result<R, tokio::task::JoinError>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    // `IMAGE_WORK_SEMAPHORE` is private and `close()` is never called on it.
    let permit = IMAGE_WORK_SEMAPHORE
        .acquire()
        .await
        .expect("IMAGE_WORK_SEMAPHORE is never closed");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
}

const SYSTEM: &str = "You describe images for an assistant that cannot see them. \
First copy out any text in the image exactly, keeping numbers, names, prices and dates. \
Then describe what the image shows: objects, people, place, layout and anything notable. \
Be complete but brief, plain text, no preamble.";

struct CheckedBytes<'a> {
    mime: &'static str,
    base64: &'a str,
    bytes: Vec<u8>,
}

fn split_data_uri(uri: &str) -> Option<(&str, &str)> {
    let rest = uri.strip_prefix("data:")?;
    let (header, data) = rest.split_once(',')?;
    let media_type = header.strip_suffix(";base64")?;
    (media_type.starts_with("image/") && media_type.is_ascii()).then_some((media_type, data))
}

/// Parses a `data:image/jpeg;base64,...` URI into an image part.
pub fn parse_data_uri(uri: &str) -> Option<ContentPart> {
    let (media_type, data) = split_data_uri(uri)?;
    Some(ContentPart::Image {
        media_type: media_type.to_owned(),
        data: data.to_owned(),
    })
}

fn check_dimensions(width: u32, height: u32) -> std::result::Result<(), String> {
    if width == 0 || height == 0 {
        return Err("each image must be at least 1x1 pixels".to_owned());
    }

    if width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(format!(
            "each image may be at most {MAX_IMAGE_SIDE} pixels per side"
        ));
    }

    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(format!(
            "each image may be at most {} Mi pixels",
            MAX_IMAGE_PIXELS >> 20
        ));
    }

    Ok(())
}

fn check_uri_bytes(uri: &str) -> std::result::Result<CheckedBytes<'_>, String> {
    let Some((media_type, base64)) = split_data_uri(uri) else {
        return Err("each image must be a base64 image data URI".to_owned());
    };

    if !matches!(
        media_type,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    ) {
        return Err("each image must be a PNG, JPEG, WebP or GIF picture".to_owned());
    }

    let Ok(bytes) = STANDARD.decode(base64) else {
        return Err("each image must be valid base64".to_owned());
    };

    let Some(mime) = image_mime(&bytes) else {
        return Err("each image must be a PNG, JPEG, WebP or GIF picture".to_owned());
    };

    if media_type != mime {
        return Err(format!("image data URI says {media_type} but holds {mime}"));
    }

    let Ok(size) = imagesize::blob_size(&bytes) else {
        return Err("each image must have readable dimensions".to_owned());
    };
    let width = u32::try_from(size.width).unwrap_or(u32::MAX);
    let height = u32::try_from(size.height).unwrap_or(u32::MAX);
    check_dimensions(width, height)?;

    Ok(CheckedBytes {
        mime,
        base64,
        bytes,
    })
}

fn open_decoder(bytes: &[u8]) -> std::result::Result<impl ImageDecoder + '_, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "each image must be a readable PNG, JPEG, WebP or GIF picture".to_owned())?;
    reader.limits(decode_limits());
    let decoder = reader
        .into_decoder()
        .map_err(|_| "each image must be a readable PNG, JPEG, WebP or GIF picture".to_owned())?;
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    Ok(decoder)
}

/// Validates every image data URI in `uris`: supported MIME matching actual bytes, valid base64,
/// readable image data, and dimensions within `MAX_IMAGE_SIDE` and `MAX_IMAGE_PIXELS`.
pub(crate) fn validate_image_uris(uris: &[String]) -> std::result::Result<(), String> {
    for uri in uris {
        let checked = check_uri_bytes(uri)?;
        let decoder = open_decoder(&checked.bytes)?;
        DynamicImage::from_decoder(decoder).map_err(|_| {
            "each image must be a readable PNG, JPEG, WebP or GIF picture".to_owned()
        })?;
    }

    Ok(())
}

fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

fn swaps_axes(turn: Orientation) -> bool {
    matches!(
        turn,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

/// A picture as it is kept: its type, bytes and size in pixels.
pub struct Picture {
    pub mime: String,
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Decodes the pictures in `uris`, skipping any that are not a readable image.
pub fn pictures(uris: &[String]) -> Vec<Picture> {
    uris.iter().filter_map(|uri| picture(uri)).collect()
}

fn picture(uri: &str) -> Option<Picture> {
    let checked = check_uri_bytes(uri).ok()?;
    let (width, height, turn) = {
        let mut decoder = open_decoder(&checked.bytes).ok()?;
        let (width, height) = decoder.dimensions();
        let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        (width, height, turn)
    };
    let (width, height) = match swaps_axes(turn) {
        true => (height, width),
        false => (width, height),
    };
    Some(Picture {
        mime: checked.mime.to_owned(),
        width,
        height,
        data: checked.bytes,
    })
}

/// Bounded, upright image parts (`<= PICTURE_SIDE` per side and `<= MAX_IMAGE_BYTES` data URI)
/// for the chat model and vision descriptions, in the order of `uris`.
pub(crate) async fn previews(uris: &[String]) -> Vec<ContentPart> {
    if uris.is_empty() {
        return Vec::new();
    }

    let owned = uris.to_vec();

    match run_image_work(move || owned.iter().filter_map(|uri| preview_part(uri)).collect()).await {
        Ok(parts) => parts,
        Err(error) => {
            log::warn!("building image previews failed: {error}");
            Vec::new()
        }
    }
}

fn preview_part(uri: &str) -> Option<ContentPart> {
    let checked = check_uri_bytes(uri).ok()?;
    let mut decoder = open_decoder(&checked.bytes).ok()?;
    let (width, height) = decoder.dimensions();
    let has_metadata = !matches!(decoder.exif_metadata(), Ok(None))
        || !matches!(decoder.xmp_metadata(), Ok(None))
        || !matches!(decoder.iptc_metadata(), Ok(None));
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    if uri.len() <= MAX_IMAGE_BYTES
        && width <= PICTURE_SIDE
        && height <= PICTURE_SIDE
        && turn == Orientation::NoTransforms
        && !has_metadata
    {
        return Some(ContentPart::Image {
            media_type: checked.mime.to_owned(),
            data: checked.base64.to_owned(),
        });
    }

    let colours = match decoder.color_type().has_color() {
        true => decoder.icc_profile().ok().flatten(),
        false => None,
    };
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turn);
    let picture = DynamicImage::ImageRgb8(opaque(picture));
    bounded_jpeg(&picture, colours)
}

fn bounded_jpeg(picture: &DynamicImage, mut colours: Option<Vec<u8>>) -> Option<ContentPart> {
    let longest = picture.width().max(picture.height());
    let first = longest.min(PICTURE_SIDE);

    for side in std::iter::once(first).chain(SMALLER_SIDES.into_iter().filter(|&s| s < first)) {
        let sized = if side == longest {
            Cow::Borrowed(picture)
        } else {
            Cow::Owned(picture.resize(side, side, FilterType::Triangle))
        };

        if let Some(icc) = colours.take()
            && let Some(bytes) = jpeg(&sized, Some(icc))
            && fits_preview_uri(bytes.len())
        {
            return Some(jpeg_part(bytes));
        }

        if let Some(bytes) = jpeg(&sized, None)
            && fits_preview_uri(bytes.len())
        {
            return Some(jpeg_part(bytes));
        }
    }

    None
}

fn fits_preview_uri(jpeg_bytes: usize) -> bool {
    JPEG_DATA_URI_PREFIX_BYTES.saturating_add(jpeg_bytes.div_ceil(3).saturating_mul(4))
        <= MAX_IMAGE_BYTES
}

fn jpeg_part(jpeg_bytes: Vec<u8>) -> ContentPart {
    ContentPart::Image {
        media_type: "image/jpeg".to_owned(),
        data: STANDARD.encode(jpeg_bytes),
    }
}

/// Moves the HEIC photos in `files` to `images` as JPEGs, since models and
/// most apps cannot show HEIC. One that cannot be converted stays a file.
pub(crate) async fn convert_photos(images: &mut Vec<String>, files: &mut Vec<Upload>) {
    let mut kept = Vec::with_capacity(files.len());
    let mut used = images
        .iter()
        .fold(0usize, |sum, image| sum.saturating_add(image.len()));

    // One at a time: a decoded photo takes a lot of memory.
    for file in std::mem::take(files) {
        let photo = matches!(imagesize::image_type(&file.data), Ok(ImageType::Heif(_)));

        if !photo || images.len() >= MAX_IMAGES {
            kept.push(file);
            continue;
        }

        let data = file.data.clone();

        match run_image_work(move || photo_uri(&data)).await {
            Ok(Ok(uri)) if used.saturating_add(uri.len()) <= MAX_IMAGES_URI_BYTES => {
                used = used.saturating_add(uri.len());
                images.push(uri);
            }
            Ok(Ok(_)) => kept.push(file),
            Ok(Err(error)) => {
                log::warn!("unable to convert a HEIC photo: {error:#}");
                kept.push(file);
            }
            Err(error) => {
                log::warn!("converting a HEIC photo failed: {error}");
                kept.push(file);
            }
        }
    }

    *files = kept;
}

/// A picture ready to draw, upright and without transparency.
struct Drawn {
    picture: DynamicImage,
    /// The ICC profile of its colours.
    colours: Option<Vec<u8>>,
}

/// The HEIC photo in `data`.
fn draw_photo(data: &[u8]) -> Result<Drawn> {
    let photo = heic_decoder::decode(data)?;
    let rgba = photo.to_rgba8()?;
    let rgba = RgbaImage::from_raw(
        u32::try_from(rgba.width)?,
        u32::try_from(rgba.height)?,
        rgba.data,
    )
    .context("the photo is not the size it says")?;
    Ok(Drawn {
        picture: DynamicImage::ImageRgb8(opaque(DynamicImage::ImageRgba8(rgba))),
        colours: photo.metadata.icc_profile,
    })
}

/// The PNG, JPEG, WebP, GIF or HEIC in `data`.
fn draw(data: &[u8]) -> Result<Drawn> {
    if matches!(imagesize::image_type(data), Ok(ImageType::Heif(_))) {
        return draw_photo(data);
    }

    let mut decoder = ImageReader::new(Cursor::new(data))
        .with_guessed_format()?
        .into_decoder()?;
    let turn = decoder.orientation()?;
    // The JPEG is written in RGB, so only the profile of an RGB picture fits it.
    let colours = match decoder.color_type().has_color() {
        true => decoder.icc_profile()?,
        false => None,
    };
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turn);
    Ok(Drawn {
        picture: DynamicImage::ImageRgb8(opaque(picture)),
        colours,
    })
}

/// The HEIC photo in `data`, upright, as the data URI of a JPEG.
fn photo_uri(data: &[u8]) -> Result<String> {
    let Drawn { picture, colours } = draw_photo(data)?;
    let jpeg = jpeg(&shown(picture), colours).context("the photo cannot be written as a JPEG")?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}

/// `picture`, no longer than `PICTURE_SIDE` on its longest side.
fn shown(picture: DynamicImage) -> DynamicImage {
    if picture.width().max(picture.height()) <= PICTURE_SIDE {
        return picture;
    }

    picture.resize(PICTURE_SIDE, PICTURE_SIDE, FilterType::Triangle)
}

/// Part of a picture, in pixels of the whole one shown upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Crop {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// A picture file as the model sees it.
pub(crate) struct View {
    pub(crate) part: ContentPart,
    /// The size of `part` in pixels.
    pub(crate) size: (u32, u32),
    /// The size of the whole picture in pixels.
    pub(crate) full: (u32, u32),
}

/// The picture in `data`, or the `crop` of it, as the model sees it. Takes long and a lot of
/// memory for a big picture.
pub(crate) fn view(data: &[u8], crop: Option<Crop>) -> Result<View> {
    let Drawn {
        mut picture,
        colours,
    } = draw(data)?;
    let full = (picture.width(), picture.height());

    if let Some(crop) = crop {
        ensure!(
            crop.width > 0 && crop.height > 0 && crop.x < full.0 && crop.y < full.1,
            "the crop is outside the picture, which is {}x{} pixels",
            full.0,
            full.1
        );
        // `crop_imm` cuts what reaches past the edges.
        picture = picture.crop_imm(crop.x, crop.y, crop.width, crop.height);
    }

    let picture = shown(picture);
    let jpeg = jpeg(&picture, colours).context("the picture cannot be written as a JPEG")?;
    Ok(View {
        part: ContentPart::Image {
            media_type: "image/jpeg".to_owned(),
            data: STANDARD.encode(jpeg),
        },
        size: (picture.width(), picture.height()),
        full,
    })
}

/// The images as parts, each after its label when there are several.
pub fn labelled(images: &[ContentPart]) -> Vec<ContentPart> {
    if images.len() < 2 {
        return images.to_vec();
    }

    images
        .iter()
        .enumerate()
        .flat_map(|(index, image)| {
            [
                ContentPart::Text {
                    text: format!("Image {}:", index + 1),
                },
                image.clone(),
            ]
        })
        .collect()
}

/// The descriptions as text parts; an image that could not be described says so.
pub fn described(descriptions: &[Option<String>]) -> Vec<ContentPart> {
    descriptions
        .iter()
        .enumerate()
        .map(|(index, description)| ContentPart::Text {
            text: match description {
                Some(text) => format!("[Image {}: {text}]", index + 1),
                None => format!("[Image {}: could not be read]", index + 1),
            },
        })
        .collect()
}

/// The longest answer locating something on a screenshot may be.
const LOCATE_TOKENS: u32 = 60;

/// The first two numbers in `text` as a point inside `size`, else `None`.
pub(crate) fn point_in(text: &str, size: (u32, u32)) -> Option<(f64, f64)> {
    let numbers: Vec<f64> = text
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|word| word.trim_matches('.').parse::<f64>().ok())
        .take(2)
        .collect();
    let [x, y] = numbers[..] else {
        return None;
    };
    let inside = x >= 0.0 && y >= 0.0 && x < f64::from(size.0) && y < f64::from(size.1);
    inside.then_some((x, y))
}

/// Describes images with a vision model.
#[derive(Clone)]
pub struct Describer {
    pub provider: Arc<dyn LlmProvider>,
    pub model: Model,
    pub user: String,
}

impl Describer {
    /// Describes every image at once, `None` for one that failed.
    pub async fn describe_all(&self, images: &[ContentPart], message: &str) -> Vec<Option<String>> {
        join_all(images.iter().map(|image| async move {
            let prompt = match message.trim() {
                "" => "The user sent this image without a message. Describe it.".to_owned(),
                message => format!(
                    "The user sent this image with the message: {message}\n\
                     Describe the whole image, not only what the message asks about."
                ),
            };

            match self.describe(image, prompt).await {
                Ok(text) => Some(text),
                Err(error) => {
                    log::warn!("unable to describe an image: {error}");
                    None
                }
            }
        }))
        .await
    }

    /// Describes a screenshot of the user's Mac, `width` by `height` pixels, for an assistant
    /// that clicks points in it while it works on `goal`; `focus` is what it looks for.
    pub async fn describe_screen(
        &self,
        jpeg: &[u8],
        size: (u32, u32),
        goal: &str,
        focus: Option<&str>,
    ) -> Result<String> {
        let (width, height) = size;
        let image = ContentPart::Image {
            media_type: "image/jpeg".to_owned(),
            data: STANDARD.encode(jpeg),
        };
        let focus = focus
            .map(|focus| format!("\nIt is looking for: {focus}"))
            .unwrap_or_default();
        let prompt = format!(
            "This is a screenshot of the user's Mac, {width} by {height} pixels. The assistant \
             is working on: {goal}{focus}\n\
             Say which app and window are in front. Copy out the text that matters. For each \
             button, field, link or item it may want to click, give its label and the pixel \
             position of its centre as (x, y), x from the left edge and y from the top."
        );
        self.describe(&image, prompt).await
    }

    /// Where `what` is on a screenshot of the user's Mac, `width` by
    /// `height` pixels, as the pixel at its centre; `None` when it is not
    /// on it.
    pub async fn locate(
        &self,
        jpeg: &[u8],
        size: (u32, u32),
        what: &str,
    ) -> Result<Option<(f64, f64)>> {
        let (width, height) = size;
        let image = ContentPart::Image {
            media_type: "image/jpeg".to_owned(),
            data: STANDARD.encode(jpeg),
        };
        let prompt = format!(
            "This is a screenshot of the user's Mac, {width} by {height} pixels. Find this on \
             it: {what}\n\
             Reply with only the pixel position of its centre as two numbers, x from the left \
             edge and y from the top, such as 412 88. Reply none when it is not on the \
             screenshot."
        );
        let text = self.ask(&image, prompt, LOCATE_TOKENS).await?;
        Ok(point_in(&text, size))
    }

    /// Describes the picture file `name`, or a crop of it.
    pub(crate) async fn describe_file(&self, image: &ContentPart, name: &str) -> Result<String> {
        let prompt = format!("The assistant opened this picture file: {name}\nDescribe it.");
        self.describe(image, prompt).await
    }

    /// What a scanned PDF page says and shows, so a text model can find it.
    pub(crate) async fn transcribe(&self, page: &ContentPart) -> Result<String> {
        let prompt = "This is one page of the user's document. Copy out all of its text, \
             then describe in one line any picture, chart or table."
            .to_owned();
        self.ask(page, prompt, 4000).await
    }

    async fn describe(&self, image: &ContentPart, prompt: String) -> Result<String> {
        self.ask(image, prompt, 1500).await
    }

    async fn ask(&self, image: &ContentPart, prompt: String, max_tokens: u32) -> Result<String> {
        let request = CompletionRequest {
            model: self.model.clone(),
            messages: vec![
                Message::system(SYSTEM),
                Message::user_with_parts(prompt, vec![image.clone()]),
            ],
            tools: Vec::new(),
            max_tokens: Some(max_tokens),
            reasoning: ReasoningLevel::Off,
            reasoning_summary: None,
            sampling: SamplingParams::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: Some(self.user.clone()),
            provider_preferences: None,
            session_id: None,
        };
        let mut stream = self.provider.complete(request);
        let mut text = String::new();

        while let Some(event) = stream.next().await {
            match event {
                Ok(StreamEvent::ContentDelta(delta)) => text.push_str(&delta),
                Ok(StreamEvent::Finished(_)) => break,
                Ok(_) => {}
                // Provider errors can echo upstream bodies; only the fact is kept.
                Err(_) => bail!("provider error"),
            }
        }

        let text = text.trim();

        if text.is_empty() {
            bail!("the vision model wrote nothing");
        }

        Ok(text.to_owned())
    }
}

/// What the user shows live as parts, each picture after a line saying when
/// it showed.
pub fn sight_parts(sight: &Sight) -> Vec<ContentPart> {
    let what = match sight.source {
        LiveSource::Screen => "The screen",
        LiveSource::Camera => "The camera",
        LiveSource::Unknown => "What the user shows",
    };
    let last = sight.frames.len().saturating_sub(1);
    sight
        .frames
        .iter()
        .enumerate()
        .flat_map(|(index, frame)| {
            let when = match index == last {
                true => "now".to_owned(),
                false => format!("{:.1} s ago", f64::from(frame.age_ms) / 1000.0),
            };
            [
                ContentPart::Text {
                    text: format!("{what} {when}:"),
                },
                ContentPart::Image {
                    media_type: "image/jpeg".to_owned(),
                    data: STANDARD.encode(&frame.jpeg),
                },
            ]
        })
        .collect()
}

/// Takes what the user showed live out of the message that opened the turn
/// started at `since`. A live message carries nothing else besides its text.
pub fn drop_sight(conversation: &mut Conversation, since: DateTime<Utc>) {
    let opener = conversation
        .entries_mut()
        .iter_mut()
        .find(|entry| entry.is_user() && entry.timestamp >= since);

    if let Some(entry) = opener
        && let EntryKind::User { parts, .. } = &mut entry.kind
    {
        *parts = None;
    }
}

/// The user message whose images `replace_with_descriptions` describes.
#[derive(Debug, Clone, Copy)]
pub enum Described {
    /// The one that opened the turn started then.
    Opener(DateTime<Utc>),
    /// The one sent into the turn at exactly that time.
    Sent(DateTime<Utc>),
}

/// What takes the place of a message's images and audio once its turn is saved, in their order.
/// `None`, or none at all, for one that could not be put in words.
#[derive(Debug, Default)]
pub struct Descriptions {
    pub images: Vec<Option<String>>,
    /// Each a whole file as `attachments::transcript` writes it.
    pub audio: Vec<Option<String>>,
}

/// Replaces the images and audio of message `of` with their descriptions, keeping those that have
/// none.
pub fn replace_with_descriptions(
    conversation: &mut Conversation,
    of: Described,
    descriptions: &Descriptions,
) {
    let Some(entry) = conversation.entries_mut().iter_mut().find(|entry| {
        entry.is_user()
            && match of {
                Described::Opener(started) => entry.timestamp >= started,
                Described::Sent(at) => entry.timestamp == at,
            }
    }) else {
        return;
    };
    let EntryKind::User {
        parts: Some(parts), ..
    } = &mut entry.kind
    else {
        return;
    };
    let mut images = Vec::new();
    let mut recordings = Vec::new();
    let mut files = Vec::new();

    for part in parts.drain(..) {
        match part {
            ContentPart::Image { .. } => images.push(part),
            ContentPart::Audio { .. } => recordings.push(part),
            _ if attachments::is_file(&part) => files.push(part),
            _ => {}
        }
    }

    let several = images.len() > 1;

    for (index, image) in images.into_iter().enumerate() {
        match descriptions.images.get(index) {
            Some(Some(text)) => parts.push(ContentPart::Text {
                text: format!("[Image {}: {text}]", index + 1),
            }),
            _ => {
                if several {
                    parts.push(ContentPart::Text {
                        text: format!("Image {}:", index + 1),
                    });
                }

                parts.push(image);
            }
        }
    }

    for (index, recording) in recordings.into_iter().enumerate() {
        if let Some(Some(text)) = descriptions.audio.get(index) {
            parts.push(ContentPart::Text { text: text.clone() });
            continue;
        }

        if let ContentPart::Audio { filename, .. } = &recording {
            parts.push(attachments::audio_label(filename));
        }

        parts.push(recording);
    }

    parts.extend(files);
}
