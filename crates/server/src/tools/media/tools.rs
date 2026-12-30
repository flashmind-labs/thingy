//! `image_gen`, `video_gen` and `media_models`.

use super::{
    input::{self, LoadedPicture, Picture, SentPictures},
    job::{Made, first_file},
    services::{Making, Picked, Service, Services, VoiceList},
    speech::{AudioTool, VoicesTool},
};
use crate::{
    account::user::User,
    apps::permissions::{ApprovalPayload, Approved, shown_text},
    protocol::{Approval, ApprovalField, FileRef},
    tools::files::{self, Loaded},
};
use anyhow::{Context, Result};
use async_trait::async_trait;
use flashmind::{
    tools::list_models::list_models,
    types::{
        FrameImage, ImageEditRequest, ImageGenRequest, ToolRegistry, VideoGenRequest,
        llm::ModelCategory,
        tool::{Tool, ToolContext, ToolResult},
    },
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Cursor, sync::Arc};
use uuid::Uuid;

/// The names the apps have drawn results of since before these tools.
pub(crate) const IMAGE: &str = "image_gen";
pub(crate) const VIDEO: &str = "video_gen";
const MODELS: &str = "media_models";

/// The card's action; apps offer no "always" for it.
const VIDEO_ACTION: &str = "make a video";
/// How long a service may take. flashmind gives a video up after 30 minutes, with a reason
/// that says it may still be charged.
const PICTURE_SECS: u64 = 10 * 60;
pub(super) const VIDEO_SECS: u64 = 40 * 60;
/// How many words of the prompt name the file.
const NAME_WORDS: usize = 6;
/// How many models one listing returns.
const LISTED: usize = 60;

/// What the media tools of a turn share.
pub(crate) struct Media {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) services: Services,
    pub(crate) sent: SentPictures,
    pub(crate) voices: Arc<dyn VoiceList>,
}

/// Registers the tools the services can do, none without a key. Only a turn someone
/// watches can answer a video's card, so `videos` says whether this one is.
pub(crate) fn register(
    registry: &mut ToolRegistry,
    media: Media,
    videos: bool,
    approved: Approved,
) {
    let pictures = media.services.can(Making::Picture);
    let speech = media.services.can(Making::Speech);
    let media = Arc::new(media);

    if pictures {
        registry.register(Arc::new(ImageTool {
            media: media.clone(),
        }));
    }

    if speech {
        registry.register(Arc::new(AudioTool {
            media: media.clone(),
        }));
        registry.register(Arc::new(VoicesTool {
            media: media.clone(),
        }));
    }

    if pictures || speech {
        registry.register(Arc::new(ModelsTool {
            services: media.services.clone(),
        }));
    }

    if videos && media.services.can(Making::Video) {
        registry.register(Arc::new(VideoTool { media, approved }));
    }
}

impl Media {
    async fn load(&self, picture: &Picture) -> Result<String, String> {
        Ok(input::load(&self.user, self.chat, &self.sent, picture)
            .await?
            .url)
    }

    async fn load_all(&self, pictures: &[Picture]) -> Result<Vec<LoadedPicture>, String> {
        let mut loaded = Vec::with_capacity(pictures.len());

        for picture in pictures {
            loaded.push(input::load(&self.user, self.chat, &self.sent, picture).await?);
        }

        Ok(loaded)
    }

    /// Keeps `made` with the chat; the value is the result the apps draw.
    pub(super) async fn keep(&self, made: Made, name: &str, picked: &Picked) -> Result<Value> {
        let mut output = keep_file(&self.user, self.chat, name, made.media_type, made.data).await?;

        if let Some(cost) = made.cost {
            output["cost_usd"] = json!(cost.to_string());
        }

        output["model"] = json!(format!("{}:{}", picked.service.as_ref(), picked.model));
        Ok(output)
    }
}

/// Keeps a made file with the chat; the value is the result the apps draw.
pub(super) async fn keep_file(
    user: &User,
    chat: Uuid,
    name: &str,
    mime: String,
    data: Vec<u8>,
) -> Result<Value> {
    let loaded = Loaded {
        name: name.to_owned(),
        mime: Some(mime),
        data,
    };
    let file = files::attachment(Some(name), loaded)?;
    let id = user
        .save_file(chat, &file.name, &file.mime, &file.data)
        .await
        .context("it was made, but could not be kept with the chat")?;
    let kept = FileRef {
        id,
        size: file.data.len() as u64,
        name: file.name,
        mime: file.mime,
    };
    Ok(files::output(&kept, file.picture, ""))
}

/// A line of an approval card.
pub(super) fn field(label: &str, value: String) -> ApprovalField {
    ApprovalField {
        label: label.to_owned(),
        value,
        item: None,
        email: None,
    }
}

/// A file name from what the call gave, else the prompt's first words.
pub(super) fn file_name(name: Option<&str>, prompt: &str) -> String {
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        return name.to_owned();
    }

    let words: Vec<String> = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(NAME_WORDS)
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}

/// How `picked` failed, for the model to correct or tell.
pub(super) fn failed(id: &str, picked: &Picked, error: &anyhow::Error) -> ToolResult {
    ToolResult::failure(
        id,
        format!(
            "{} could not make it with {}: {error:#}",
            picked.service.name(),
            picked.model
        ),
    )
}

const MAX_EDIT_BOXES: usize = 16;
const BOX_SCALE: u16 = 1000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EditBox {
    ymin: u16,
    xmin: u16,
    ymax: u16,
    xmax: u16,
}

impl EditBox {
    fn validate(self, index: usize) -> Result<(), String> {
        if self.ymax > BOX_SCALE || self.xmax > BOX_SCALE {
            return Err(format!(
                "edit_boxes[{index}] coordinates must be between 0 and {BOX_SCALE}."
            ));
        }

        if self.ymin >= self.ymax || self.xmin >= self.xmax {
            return Err(format!(
                "edit_boxes[{index}] must have ymin < ymax and xmin < xmax."
            ));
        }

        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    prompt: String,
    model: Option<String>,
    #[serde(default)]
    images: Vec<Picture>,
    #[serde(default)]
    edit_boxes: Vec<EditBox>,
    aspect_ratio: Option<String>,
    size: Option<String>,
    name: Option<String>,
}

struct ImageTool {
    media: Arc<Media>,
}

#[async_trait]
impl Tool for ImageTool {
    fn name(&self) -> &str {
        IMAGE
    }

    fn description(&self) -> &str {
        "Make a picture from a description, or change or combine pictures: give them as `images`. \
         Refer to `images` in order as `image 1`, `image 2` in `prompt`. When the user marks \
         colored boxes or regions on a guide copy, pass the clean base picture first (`image 1`) \
         and the marked guide second (`image 2`), name the actual objects inside each colored \
         region (`Inside the red box in image 2, replace the wooden sign with...`), state only \
         the requested operations rather than re-describing the whole scene, and end with a \
         positive preservation clause (`Keep everything outside those regions identical to \
         image 1.`) without negative prompts. Pass `edit_boxes` (normalized 0..1000 bounds) when \
         the user locks unmarked pixels so untouched areas stay lossless. The user sees the \
         result in the chat, so do not send it again; its file id lets you change it further. \
         One picture per call."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "minLength": 1, "description": "For a new picture, what it shows; with `images`, the specific operations on `image 1` (using `image 2` color regions when present) and a positive clause keeping unmarked parts identical to `image 1`" },
                "images": { "type": "array", "maxItems": 4, "items": input::schema("A picture to work from"), "description": "Pictures in order (`image 1`, `image 2`, ...): clean base picture first, optional color-marked guide second" },
                "edit_boxes": {
                    "type": "array",
                    "maxItems": MAX_EDIT_BOXES,
                    "description": "Normalized 0..1000 boxes on `image 1` whose interiors may change; pixels outside these feathered regions stay identical to `image 1`. Give only for local region edits when locking unmarked pixels, never for whole-image lighting or style changes",
                    "items": {
                        "type": "object",
                        "properties": {
                            "ymin": { "type": "integer", "minimum": 0, "maximum": BOX_SCALE },
                            "xmin": { "type": "integer", "minimum": 0, "maximum": BOX_SCALE },
                            "ymax": { "type": "integer", "minimum": 0, "maximum": BOX_SCALE },
                            "xmax": { "type": "integer", "minimum": 0, "maximum": BOX_SCALE }
                        },
                        "required": ["ymin", "xmin", "ymax", "xmax"],
                        "additionalProperties": false
                    }
                },
                "model": { "type": "string", "description": "As service:model (for example fal:alibaba/qwen-image-3.5/edit or venice:qwen-image-3-5-edit). Leave out for the default; pass it whenever the user specifies a model" },
                "aspect_ratio": { "type": "string", "description": "Such as 1:1, 16:9 or 9:16" },
                "size": { "type": "string", "description": "Such as 1024x1024 or 2K, where the model takes one" },
                "name": { "type": "string", "maxLength": 100, "description": "A short file name; from the prompt when left out" }
            },
            "required": ["prompt"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(PICTURE_SECS)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Making a picture…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: ImageArgs = match ctx.parse_args(IMAGE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        if !args.edit_boxes.is_empty() {
            if args.images.is_empty() {
                return Ok(ToolResult::failure(
                    id,
                    "edit_boxes requires at least one base picture in `images`.",
                ));
            }

            if args.edit_boxes.len() > MAX_EDIT_BOXES {
                return Ok(ToolResult::failure(
                    id,
                    format!("At most {MAX_EDIT_BOXES} edit_boxes are allowed."),
                ));
            }

            for (index, region) in args.edit_boxes.iter().enumerate() {
                if let Err(reason) = region.validate(index) {
                    return Ok(ToolResult::failure(id, reason));
                }
            }
        }

        let making = match args.images.is_empty() {
            true => Making::Picture,
            false => Making::Edit,
        };
        let picked = match self.media.services.pick(args.model.as_deref(), making) {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        let loaded = match self.media.load_all(&args.images).await {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let base_bytes = (!args.edit_boxes.is_empty())
            .then(|| loaded.first().map(|pic| pic.bytes.clone()))
            .flatten();
        let edit_boxes = args.edit_boxes;
        let sources: Vec<Picture> = loaded.iter().map(|pic| pic.source.clone()).collect();
        let images: Vec<String> = loaded.into_iter().map(|pic| pic.url).collect();
        let prompt = args.prompt;
        let name = file_name(args.name.as_deref(), &prompt);
        let stream = if images.is_empty() {
            picked.client.generate_image(ImageGenRequest {
                model: picked.model.clone(),
                prompt: prompt.clone(),
                size: args.size,
                aspect_ratio: args.aspect_ratio,
                quality: None,
                style: None,
                n: None,
                input_references: Vec::new(),
                output_format: None,
            })
        } else {
            // fal edit endpoints size from the input picture or custom options and reject these.
            let (resolution, aspect_ratio) = if picked.service == Service::Fal {
                (None, None)
            } else {
                (args.size, args.aspect_ratio)
            };
            picked.client.edit_image(ImageEditRequest {
                model: picked.model.clone(),
                prompt: prompt.clone(),
                images,
                resolution,
                aspect_ratio,
                quality: None,
                mask: None,
                output_format: None,
            })
        };

        let made = async {
            let mut made = first_file(stream, &ctx).await?;

            if let Some(base) = base_bytes {
                let boxes = edit_boxes.clone();
                let edited_bytes = made.data;
                let stitched = tokio::task::spawn_blocking(move || {
                    stitch_edit_boxes(&base, &edited_bytes, &boxes)
                })
                .await
                .context("pixel-lock stitch task failed")??;
                made.data = stitched;
                made.media_type = "image/png".to_owned();
            }

            let mut output = self.media.keep(made, &name, &picked).await?;
            output["prompt"] = json!(prompt);

            if !sources.is_empty() {
                output["sources"] = json!(sources);
            }

            if !edit_boxes.is_empty() {
                output["locked_pixels"] = json!(true);
            }

            anyhow::Ok(output)
        };
        Ok(match made.await {
            Ok(output) => ToolResult::success(id, output.to_string()),
            Err(error) => failed(id, &picked, &error),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VideoArgs {
    prompt: String,
    model: Option<String>,
    first_frame: Option<Picture>,
    last_frame: Option<Picture>,
    #[serde(default)]
    references: Vec<Picture>,
    seconds: Option<u32>,
    resolution: Option<String>,
    aspect_ratio: Option<String>,
    sound: Option<bool>,
    name: Option<String>,
}

struct VideoTool {
    media: Arc<Media>,
    /// The call the user just allowed.
    approved: Approved,
}

/// The card a video waits on: what it makes, with what, and on whose money.
fn card(args: &VideoArgs, picked: &Picked, price: Option<Decimal>) -> Approval {
    let mut fields = vec![
        field("Video", shown_text(&args.prompt)),
        field(
            "Model",
            shown_text(&format!("{} on {}", picked.model, picked.service.name())),
        ),
        field(
            "Length",
            args.seconds
                .map_or("The model's usual".to_owned(), |s| format!("{s} seconds")),
        ),
    ];
    let shape: Vec<&str> = [&args.resolution, &args.aspect_ratio]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();

    if !shape.is_empty() {
        fields.push(field("Size", shown_text(&shape.join(", "))));
    }

    if let Some(sound) = args.sound {
        fields.push(field("Sound", if sound { "Yes" } else { "No" }.to_owned()));
    }

    let pictures = usize::from(args.first_frame.is_some())
        + usize::from(args.last_frame.is_some())
        + args.references.len();

    if pictures > 0 {
        fields.push(field(
            "Sends",
            match pictures {
                1 => "1 picture from this chat".to_owned(),
                n => format!("{n} pictures from this chat"),
            },
        ));
    }

    let account = format!("on this server's {} account", picked.service.name());
    fields.push(field(
        "Cost",
        match price {
            Some(price) => format!("About ${price:.2} {account}"),
            None => format!("Not known before it is made, {account}"),
        },
    ));
    Approval {
        app: "Video".to_owned(),
        action: VIDEO_ACTION.to_owned(),
        fields,
        arguments: String::new(),
    }
}

#[async_trait]
impl Tool for VideoTool {
    fn name(&self) -> &str {
        VIDEO
    }

    fn description(&self) -> &str {
        "Make a short video from a description, or from a picture as its first or last frame. It \
         takes from half a minute to several minutes and costs far more than a picture, so make \
         one only when the user asks for a video. The user sees a card with the model, length \
         and size, and it runs once they allow it. Models take only some lengths, sizes and \
         shapes: leave those out unless the user cares, and read a refusal for what it takes. \
         The user sees the result in the chat, so do not send it again."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "minLength": 1, "description": "What happens: subject, action, camera and style" },
                "first_frame": input::schema("The picture the video starts from"),
                "last_frame": input::schema("The picture the video ends on, where the model takes one"),
                "references": { "type": "array", "items": input::schema("A picture that guides the look"), "description": "Pictures that guide the look without being a frame" },
                "model": { "type": "string", "description": "As service:model from media_models. Leave out for the usual one; give it when the user names a model or service" },
                "seconds": { "type": "integer", "minimum": 1, "description": "Length in seconds" },
                "resolution": { "type": "string", "description": "Such as 720p or 1080p" },
                "aspect_ratio": { "type": "string", "description": "Such as 16:9 or 9:16" },
                "sound": { "type": "boolean", "description": "Whether it has sound, where the model can choose" },
                "name": { "type": "string", "maxLength": 100, "description": "A short file name; from the prompt when left out" }
            },
            "required": ["prompt"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(VIDEO_SECS)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Making a video…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: VideoArgs = match ctx.parse_args(VIDEO) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let making = match (&args.first_frame, &args.last_frame, args.references.len()) {
            (None, None, 0) => Making::Video,
            (Some(_), None, 0) => Making::VideoFromPicture,
            _ => Making::VideoFromPictures,
        };
        let picked = match self.media.services.pick(args.model.as_deref(), making) {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        // Read before asking, so the user never allows a call that cannot run.
        let mut frame_images = Vec::new();

        for (picture, frame_type) in [
            (&args.first_frame, "first_frame"),
            (&args.last_frame, "last_frame"),
        ] {
            let Some(picture) = picture else { continue };

            match self.media.load(picture).await {
                Ok(url) => frame_images.push(FrameImage {
                    url,
                    frame_type: frame_type.to_owned(),
                }),
                Err(reason) => return Ok(ToolResult::failure(id, reason)),
            }
        }

        let input_references = match self.media.load_all(&args.references).await {
            Ok(references) => references.into_iter().map(|pic| pic.url).collect(),
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let request = VideoGenRequest {
            model: picked.model.clone(),
            description: args.prompt.clone(),
            resolution: args.resolution.clone(),
            aspect_ratio: args.aspect_ratio.clone(),
            duration: args.seconds,
            generate_audio: args.sound,
            frame_images,
            input_references,
            video_references: Vec::new(),
        };

        if let Some(reason) = picked.service.refuses(&request) {
            return Ok(ToolResult::failure(id, reason));
        }

        if self.approved.take(self.name(), id, &ctx.args).is_none() {
            let price = self.media.services.price(&picked, &request).await;
            let approval = card(&args, &picked, price);
            return Ok(ToolResult::interrupt(
                id,
                Arc::new(ApprovalPayload { approval }),
            ));
        }

        let name = file_name(args.name.as_deref(), &args.prompt);
        let stream = picked.client.generate_video(request);
        let made = async {
            let made = first_file(stream, &ctx).await?;
            self.media.keep(made, &name, &picked).await
        };
        Ok(match made.await {
            Ok(output) => ToolResult::success(id, output.to_string()),
            Err(error) => failed(id, &picked, &error),
        })
    }
}

/// What `media_models` lists.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Picture,
    PictureEdit,
    Video,
    VideoFromPicture,
    Speech,
}

impl From<Kind> for ModelCategory {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Picture => Self::ImageGeneration,
            Kind::PictureEdit => Self::ImageEditing,
            Kind::Video => Self::VideoGeneration,
            Kind::VideoFromPicture => Self::ImageToVideo,
            Kind::Speech => Self::Tts,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelsArgs {
    makes: Kind,
    query: Option<String>,
}

struct ModelsTool {
    services: Services,
}

#[async_trait]
impl Tool for ModelsTool {
    fn name(&self) -> &str {
        MODELS
    }

    fn description(&self) -> &str {
        "List the models image_gen, video_gen and audio_gen can use now, from every service this server has \
         a key for, newest first. Use it when the user names a model, a maker or a service, or \
         when the usual model refuses. Give the ID it returns as `model`."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "makes": { "type": "string", "enum": ["picture", "picture_edit", "video", "video_from_picture", "speech"] },
                "query": { "type": "string", "description": "Part of a model's name or ID, such as veo or flux" }
            },
            "required": ["makes"],
            "additionalProperties": false
        })
    }

    fn humanize(&self, _args: &Value) -> String {
        "Looking up models…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: ModelsArgs = match ctx.parse_args(MODELS) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };
        let registry = self.services.registry();
        let listing = list_models(
            &registry,
            Some(args.makes.into()),
            None,
            args.query.as_deref(),
        );
        let mut models = match listing.await {
            Ok(models) => models,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!("Could not list the models: {error:#}"),
                ));
            }
        };
        models.sort_by_key(|model| std::cmp::Reverse(model.created_at));
        let total = models.len();
        let shown: Vec<Value> = models
            .into_iter()
            .take(LISTED)
            .map(|model| json!({ "model": model.id, "name": model.name }))
            .collect();
        let result = json!({
            "services_with_a_key": self.services.slugs(),
            "found": total,
            "models": shown,
        });
        Ok(ToolResult::success(id, result.to_string()))
    }
}

/// Composites `edited_bytes` onto `base_bytes` inside `boxes` (normalized `0..1000`) with
/// padding and smoothstep feathering, keeping untouched pixels identical to `base_bytes`.
fn stitch_edit_boxes(base_bytes: &[u8], edited_bytes: &[u8], boxes: &[EditBox]) -> Result<Vec<u8>> {
    use image::{ImageFormat, imageops::FilterType};

    let base = image::load_from_memory(base_bytes)
        .context("could not decode base picture")?
        .to_rgba8();
    let (width, height) = base.dimensions();
    let edited_raw = image::load_from_memory(edited_bytes)
        .context("could not decode edited picture")?
        .to_rgba8();
    let edited = if edited_raw.dimensions() == (width, height) {
        edited_raw
    } else {
        image::imageops::resize(&edited_raw, width, height, FilterType::Lanczos3)
    };

    let max_dim = width.max(height) as f32;
    let pad = (max_dim * 0.025).max(8.0);
    let feather = (max_dim * 0.035).max(12.0);
    let scale = f32::from(BOX_SCALE);

    struct PixelBounds {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    }

    let pixel_boxes: Vec<PixelBounds> = boxes
        .iter()
        .map(|b| PixelBounds {
            x0: (f32::from(b.xmin) / scale) * (width as f32) - pad,
            y0: (f32::from(b.ymin) / scale) * (height as f32) - pad,
            x1: (f32::from(b.xmax) / scale) * (width as f32) + pad,
            y1: (f32::from(b.ymax) / scale) * (height as f32) + pad,
        })
        .collect();

    let mut out = base;

    for (x, y, base_px) in out.enumerate_pixels_mut() {
        let fx = x as f32 + 0.5;
        let fy = y as f32 + 0.5;
        let mut alpha = 0.0_f32;

        for region in &pixel_boxes {
            let dx = (region.x0 - fx).max(0.0).max(fx - region.x1);
            let dy = (region.y0 - fy).max(0.0).max(fy - region.y1);
            let dist = dx.hypot(dy);

            if dist <= 0.0 {
                alpha = 1.0;
                break;
            }

            if dist < feather {
                let t = dist / feather;
                let smooth = 1.0 - t * t * (3.0 - 2.0 * t);
                alpha = alpha.max(smooth);
            }
        }

        if alpha <= 0.0 {
            continue;
        }

        let ed_px = edited.get_pixel(x, y);

        if alpha >= 1.0 {
            *base_px = *ed_px;
            continue;
        }

        for ch in 0..4 {
            let b = f32::from(base_px.0[ch]);
            let e = f32::from(ed_px.0[ch]);
            base_px.0[ch] = (b + (e - b) * alpha).round().clamp(0.0, 255.0) as u8;
        }
    }

    let mut png = Vec::new();
    out.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .context("could not encode stitched picture")?;
    Ok(png)
}
