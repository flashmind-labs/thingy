//! Keeps the pictures and files app tools return with the chat, so the model can send one to
//! the user with `send_file` instead of describing it. Nothing is posted unless it does.

use crate::{
    account::user::User,
    agent::images::run_image_work,
    tools::files::{self, Loaded, MAX_FILE},
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    tools::mcp::{MAX_BLOB_BYTES, McpBlob, McpContent, McpToolCallResult},
    types::{
        ContentPart,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use image::{
    DynamicImage, ImageEncoder, RgbImage, codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use serde_json::Value;
use std::{borrow::Cow, sync::Arc};
use uuid::Uuid;

/// The pictures the model reads.
const PICTURES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/// The longest sides a picture too big for the model is shrunk to, in turn.
const SIDES: [u32; 7] = [1600, 1280, 1024, 800, 640, 480, 320];
/// The JPEG quality of a shrunk picture.
const QUALITY: u8 = 85;
/// The size a shrunk picture keeps under, leaving room below the model's limit.
const ROOM: usize = MAX_BLOB_BYTES - 32 * 1024;

/// The result the model gets from an MCP call: its text, with each file at full size. Unlike
/// flashmind's conversion, a file the model cannot take does not fail the call: `Kept` keeps
/// it and shows the model a smaller copy, or a line saying how to send it.
pub(crate) fn tool_result(result: McpToolCallResult, tool_call_id: &str) -> ToolResult {
    // A failed call says only its text; a file it carries never matters, whatever its size.
    if result.is_error {
        let said: Vec<&str> = result
            .content
            .iter()
            .filter_map(McpContent::as_text)
            .collect();
        return ToolResult::failure(tool_call_id, said.join("\n"));
    }

    let mut text = Vec::new();
    let mut parts = Vec::new();

    for content in result.content {
        match content {
            McpContent::Blob(blob) => parts.push(full_part(blob)),
            McpContent::Text(said) | McpContent::Other(said) => text.push(said),
        }
    }

    ToolResult::success(tool_call_id, text.join("\n")).with_parts(parts)
}

/// `blob` as a part, whatever its size: a picture the model reads, or else a document.
fn full_part(blob: McpBlob) -> ContentPart {
    let filename = blob.name().to_owned();
    let media_type = blob.mime_type.unwrap_or_default();

    if PICTURES.contains(&media_type.as_str()) {
        ContentPart::Image {
            media_type,
            data: blob.data,
        }
    } else {
        ContentPart::Document {
            media_type,
            filename,
            data: blob.data,
        }
    }
}

/// Wraps each tool so the files in its successful results are kept in chat `chat`.
pub(crate) fn wrap(tools: Vec<Arc<dyn Tool>>, files: &ChatFiles) -> Vec<Arc<dyn Tool>> {
    tools
        .into_iter()
        .map(|tool| {
            Arc::new(Kept {
                tool,
                files: files.clone(),
            }) as Arc<dyn Tool>
        })
        .collect()
}

/// Where a turn keeps the files its tools return: the user's chat.
#[derive(Clone)]
pub(crate) struct ChatFiles {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
}

impl ChatFiles {
    /// Keeps `loaded` with the chat and returns the line telling the model how to send it.
    pub(crate) async fn keep(&self, loaded: Loaded) -> Option<String> {
        let attachment = files::attachment(None, loaded).ok()?;
        let saved = self
            .user
            .save_file(
                self.chat,
                &attachment.name,
                &attachment.mime,
                &attachment.data,
            )
            .await;
        let id = match saved {
            Ok(id) => id,
            Err(error) => {
                log::warn!("apps: unable to keep a tool's file: {error:#}");
                return None;
            }
        };

        let what = if attachment.picture {
            "Picture"
        } else {
            "File"
        };
        Some(format!(
            "{what} {} kept as file {id}; if the user wants it, send it with send_file and \
             source.file_id=\"{id}\".",
            attachment.name
        ))
    }
}

struct Kept {
    tool: Arc<dyn Tool>,
    files: ChatFiles,
}

#[async_trait]
impl Tool for Kept {
    fn name(&self) -> &str {
        self.tool.name()
    }

    fn description(&self) -> &str {
        self.tool.description()
    }

    fn parameters(&self) -> Value {
        self.tool.parameters()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let mut result = self.tool.execute(ctx).await?;

        // A failed call keeps nothing.
        let ToolResult::Success { content, .. } = &mut result else {
            return Ok(result);
        };

        let mut lines = Vec::new();
        let mut shown = Vec::new();

        for part in std::mem::take(content) {
            let Some((name, mime, encoded)) = file_of(&part) else {
                shown.push(part);
                continue;
            };

            let Some(data) = decode(encoded) else {
                if decoded_size(encoded) > MAX_BLOB_BYTES {
                    lines
                        .push("A file the tool returned is too big to keep or to show you.".into());
                } else {
                    shown.push(part);
                }
                continue;
            };

            let (name, mime) = (name.to_owned(), mime.to_owned());
            let (fitted, note) = fit(part, &data).await;
            shown.extend(fitted);

            let line = self
                .files
                .keep(Loaded {
                    name,
                    mime: Some(mime),
                    data,
                })
                .await;
            match (line, note) {
                (Some(line), Some(note)) => lines.push(format!("{line} {note}")),
                (Some(line), None) => lines.push(line),
                (None, Some(note)) => lines.push(format!(
                    "A file the tool returned could not be kept. {note}"
                )),
                (None, None) => {}
            }
        }

        *content = shown;

        if !lines.is_empty() {
            lines.push(String::new());
            result.prepend_text(&lines.join("\n"));
        }

        Ok(result)
    }

    fn timeout_secs(&self) -> Option<u64> {
        self.tool.timeout_secs()
    }

    fn max_output_bytes(&self) -> usize {
        self.tool.max_output_bytes()
    }

    fn max_output_lines(&self) -> usize {
        self.tool.max_output_lines()
    }

    fn humanize(&self, args: &Value) -> String {
        self.tool.humanize(args)
    }

    fn concurrent(&self) -> bool {
        self.tool.concurrent()
    }
}

/// A file part's name, type and base64 data.
fn file_of(part: &ContentPart) -> Option<(&str, &str, &str)> {
    match part {
        ContentPart::Image { media_type, data } => Some(("picture", media_type, data)),
        ContentPart::Document {
            media_type,
            filename,
            data,
        }
        | ContentPart::Video {
            media_type,
            filename,
            data,
        }
        | ContentPart::Audio {
            media_type,
            filename,
            data,
        } => Some((filename, media_type, data)),
        _ => None,
    }
}

/// The size of base64 `data` once decoded, near enough to check limits.
fn decoded_size(data: &str) -> usize {
    data.len() / 4 * 3
}

/// Base64 `data` decoded, if it is at most `MAX_FILE` bytes.
fn decode(data: &str) -> Option<Vec<u8>> {
    if decoded_size(data) as u64 > MAX_FILE {
        return None;
    }

    STANDARD.decode(data).ok()
}

/// What the model gets for a file part holding `data`: the part, a smaller copy, or nothing,
/// with a note on what it got instead.
async fn fit(part: ContentPart, data: &[u8]) -> (Option<ContentPart>, Option<String>) {
    let size = data.len();
    let readable = match &part {
        ContentPart::Document { media_type, .. } => media_type == "application/pdf",
        _ => true,
    };

    if size <= MAX_BLOB_BYTES && readable {
        return (Some(part), None);
    }

    let too_big = format!(
        "It is {} KB, over the {} KB you can take, so you do not see it.",
        size.div_ceil(1024),
        MAX_BLOB_BYTES / 1024
    );

    match part {
        ContentPart::Image { .. } => {
            let data = data.to_vec();
            match run_image_work(move || shrink(&data)).await {
                Ok(Some(smaller)) => {
                    let note = format!(
                        "You see a smaller copy, {}x{} JPEG; the kept file is the full picture.",
                        smaller.width, smaller.height
                    );
                    let part = ContentPart::Image {
                        media_type: "image/jpeg".into(),
                        data: STANDARD.encode(smaller.jpeg),
                    };
                    (Some(part), Some(note))
                }
                Ok(None) => (None, Some(too_big)),
                Err(error) => {
                    log::warn!("apps: unable to shrink a tool's picture: {error}");
                    (None, Some(too_big))
                }
            }
        }
        ContentPart::Document { media_type, .. } if size <= MAX_BLOB_BYTES => {
            let what = if media_type.is_empty() {
                "of an unknown type".to_owned()
            } else {
                media_type
            };
            (None, Some(format!("It is {what}, which you cannot read.")))
        }
        _ => (None, Some(too_big)),
    }
}

/// A picture shrunk to fit the model.
struct Smaller {
    jpeg: Vec<u8>,
    width: u32,
    height: u32,
}

/// The picture in `data` as a JPEG under `ROOM`: full size if that fits, else at the first of
/// `SIDES` that does. `None` when it cannot be read or nothing fits.
fn shrink(data: &[u8]) -> Option<Smaller> {
    let picture = DynamicImage::ImageRgb8(opaque(image::load_from_memory(data).ok()?));
    let longest = picture.width().max(picture.height());

    std::iter::once(longest)
        .chain(SIDES.into_iter().filter(|side| *side < longest))
        .find_map(|side| {
            let sized = if side == longest {
                Cow::Borrowed(&picture)
            } else {
                Cow::Owned(picture.resize(side, side, FilterType::Triangle))
            };
            let jpeg = jpeg(&sized, None)?;

            (jpeg.len() <= ROOM).then(|| Smaller {
                jpeg,
                width: sized.width(),
                height: sized.height(),
            })
        })
}

/// `picture` without transparency, its see-through parts on white, since JPEG has none.
pub(crate) fn opaque(picture: DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.into_rgb8();
    }

    let rgba = picture.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over_white = |channel: u8| {
            let alpha = u16::from(a);
            // At most 255 * 255 + 255 * 255 over 255, so it fits a `u8`.
            ((u16::from(channel) * alpha + 255 * (255 - alpha)) / 255) as u8
        };
        image::Rgb([over_white(r), over_white(g), over_white(b)])
    })
}

/// `picture`, an RGB image in the colours of the ICC profile `colours`, encoded as a JPEG.
pub(crate) fn jpeg(picture: &DynamicImage, colours: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);

    if let Some(colours) = colours {
        encoder.set_icc_profile(colours).ok()?;
    }

    encoder
        .write_image(
            picture.as_bytes(),
            picture.width(),
            picture.height(),
            picture.color().into(),
        )
        .ok()?;
    Some(out)
}
