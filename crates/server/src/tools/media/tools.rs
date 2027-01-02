//! `image_gen`, `image_edit`, `video_gen` and `media_models`.

use super::{
    consent::{self, Bill},
    crop::{
        self, Crop, EditPolygon, ExpandPadding, ExpandedCanvas, LockedBoxes,
        MAX_EDIT_POLYGON_POINTS, MAX_EDIT_POLYGONS, MIN_EDIT_POLYGON_POINTS,
        validate_edit_polygons,
    },
    input::{self, LoadedPicture, Picture, SentPictures},
    job::{Made, first_file, first_file_with},
    locate::{ImageLocateTool, VisionContext},
    providers::normalize_usd,
    services::{Making, Picked, Service, Services, VoiceList},
    speech::{AUDIO, AudioTool, VoicesTool},
};
use crate::{
    account::user::User,
    agent::images::run_image_work,
    apps::permissions::{ApprovalPayload, Approved, shown_text},
    protocol::{Approval, ApprovalField, FileRef, ImageEditFailure},
    tools::files::{self, Loaded},
};
use anyhow::{Context, Result};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    tools::list_models::list_models,
    types::{
        EDIT_BOX_SCALE, EditBox, FrameImage, ImageEditOptions, ImageEditProfile, ImageEditRequest,
        ImageGenRequest, ImageOutputFormat, MAX_EDIT_BOXES, ToolRegistry, VideoGenRequest,
        llm::ModelCategory,
        tool::{Tool, ToolContext, ToolResult},
        validate_edit_boxes,
    },
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// The names the apps have drawn results of since before these tools.
pub(crate) const IMAGE: &str = "image_gen";
pub(crate) const EDIT: &str = "image_edit";
pub(crate) const VIDEO: &str = "video_gen";
const MODELS: &str = "media_models";

/// The card's action; apps offer no "always" for it.
const VIDEO_ACTION: &str = "make a video";
/// How long a service may take. flashmind gives a video up after 30 minutes, with a reason
/// that says it may still be charged.
pub(super) const PICTURE_SECS: u64 = 10 * 60;
pub(super) const VIDEO_SECS: u64 = 40 * 60;
/// How many words of the prompt name the file.
const NAME_WORDS: usize = 6;
/// How many models one listing returns.
const LISTED: usize = 60;

/// The model a media call runs on, shown with what it was called with.
#[derive(Debug, Clone)]
pub(crate) struct ModelUsed {
    /// As `service:model`, the way a call names it.
    pub(crate) model: String,
    pub(crate) provider: &'static str,
}

impl ModelUsed {
    /// The model a call of tool `name` with `args` runs on; `None` for another
    /// tool, or a call no service takes.
    pub(crate) fn of(services: &Services, name: &str, args: &Value) -> Option<Self> {
        let given = |key: &str| match args.get(key) {
            Some(Value::Array(items)) => !items.is_empty(),
            value => value.is_some_and(|value| !value.is_null()),
        };
        let making = match name {
            IMAGE if !given("images") => Making::Picture,
            IMAGE | EDIT => Making::Edit,
            VIDEO => video_making(
                given("first_frame"),
                given("last_frame"),
                given("references"),
            ),
            AUDIO => Making::Speech,
            _ => return None,
        };
        let named = args.get("model").and_then(Value::as_str);
        let picked = services.pick(named, making).ok()?;
        // The call picks fal's endpoint only once it reads what each takes, so this names
        // the model.
        let model = match (name, picked.service) {
            (VIDEO, Service::Fal) => picked.model.trim_end_matches("/text-to-video"),
            _ => &picked.model,
        };

        Some(Self {
            model: format!("{}:{model}", picked.service.as_ref()),
            provider: picked.service.name(),
        })
    }

    /// `args` with the model and the service it runs on.
    pub(crate) fn name_in(&self, args: &Value) -> Value {
        let mut args = args.clone();

        if let Value::Object(fields) = &mut args {
            fields.insert("model".to_owned(), json!(self.model));
            fields.insert("provider".to_owned(), json!(self.provider));
        }

        args
    }
}

fn video_making(first_frame: bool, last_frame: bool, references: bool) -> Making {
    match (first_frame, last_frame, references) {
        (false, false, false) => Making::Video,
        (true, false, false) => Making::VideoFromPicture,
        _ => Making::VideoFromPictures,
    }
}

/// What the media tools of a turn share.
pub(crate) struct Media {
    pub(crate) user: Arc<User>,
    pub(crate) chat: Uuid,
    pub(crate) services: Services,
    pub(crate) sent: SentPictures,
    pub(crate) voices: Arc<dyn VoiceList>,
    pub(crate) vision: Option<VisionContext>,
}

/// Registers the tools the services can do, none without a key. Only a turn someone
/// `watched` can answer a card, so another has just what costs no money. Returns the services
/// the tools run on.
pub(crate) fn register(
    registry: &mut ToolRegistry,
    mut media: Media,
    watched: bool,
    approved: Approved,
) -> Services {
    if !watched {
        media.services = media.services.free_only();
    }

    let pictures = media.services.can(Making::Picture);
    let edits = media.services.can(Making::Edit);
    let speech = media.services.can(Making::Speech);
    let services = media.services.clone();
    let media = Arc::new(media);

    if pictures {
        registry.register(Arc::new(ImageTool {
            media: media.clone(),
            approved: approved.clone(),
        }));
    }

    if edits {
        registry.register(Arc::new(ImageEditTool {
            media: media.clone(),
            approved: approved.clone(),
        }));
    }

    if media.vision.is_some() {
        registry.register(Arc::new(ImageLocateTool {
            media: media.clone(),
        }));
    }

    if speech {
        registry.register(Arc::new(AudioTool {
            media: media.clone(),
            approved: approved.clone(),
        }));
        registry.register(Arc::new(VoicesTool {
            media: media.clone(),
        }));
    }

    let videos = media.services.can(Making::Video);

    if pictures || edits || speech || videos {
        registry.register(Arc::new(ModelsTool {
            services: media.services.clone(),
        }));
    }

    if videos {
        registry.register(Arc::new(VideoTool { media, approved }));
    }

    services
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

    /// The audio file kept in this chat as `file_id`, as a `data:` URL.
    async fn load_audio(&self, file_id: &str) -> Result<String, String> {
        let file = files::kept(&self.user, self.chat, file_id, files::MAX_FILE).await?;
        let mime = file
            .mime
            .filter(|mime| mime.starts_with("audio/"))
            .ok_or_else(|| format!("{} is not an audio file.", file.name))?;

        Ok(format!("data:{mime};base64,{}", STANDARD.encode(file.data)))
    }

    /// Keeps `made` with the chat; the value is the result the apps draw.
    pub(super) async fn keep(&self, made: Made, name: &str, picked: &Picked) -> Result<Value> {
        let (_, output) = self.keep_with_ref(made, name, picked).await?;
        Ok(output)
    }

    async fn keep_with_ref(
        &self,
        made: Made,
        name: &str,
        picked: &Picked,
    ) -> Result<(FileRef, Value)> {
        let (kept, mut output) =
            keep_file_with_ref(&self.user, self.chat, name, made.media_type, made.data).await?;

        if let Some(cost) = made.cost {
            output["cost_usd"] = json!(normalize_usd(cost).to_string());
        }
        if let Some(input_tokens) = made.input_tokens {
            output["input_tokens"] = json!(input_tokens);
        }
        if let Some(output_tokens) = made.output_tokens {
            output["output_tokens"] = json!(output_tokens);
        }
        if let Some(total_tokens) = made.total_tokens {
            output["total_tokens"] = json!(total_tokens);
        }

        output["model"] = json!(format!("{}:{}", picked.service.as_ref(), picked.model));
        Ok((kept, output))
    }

    /// Resolves kept file metadata for any `Picture::FileId` in `sources` so clients can
    /// reconstruct `Original -> v1` lineage when a base picture was never attached in chat.
    async fn resolve_source_files(&self, sources: &[Picture]) -> Vec<FileRef> {
        let mut out: Vec<FileRef> = Vec::new();

        for source in sources {
            let Picture::FileId(fid) = source else {
                continue;
            };

            if out.iter().any(|existing| existing.id == *fid) {
                continue;
            }

            if let Ok(Some(file)) = self.user.kept_file(self.chat, fid).await {
                out.push(file);
            }
        }

        out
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
    let (_, output) = keep_file_with_ref(user, chat, name, mime, data).await?;
    Ok(output)
}

async fn keep_file_with_ref(
    user: &User,
    chat: Uuid,
    name: &str,
    mime: String,
    data: Vec<u8>,
) -> Result<(FileRef, Value)> {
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
    let output = files::output(&kept, file.picture, "");
    Ok((kept, output))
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

/// Strips Set-of-Mark grounding preambles so generated file names describe the edit.
fn strip_edit_preamble(prompt: &str) -> &str {
    let mut rest = prompt.trim();

    loop {
        rest = rest.trim_start_matches(['-', '*', ' ', '\t', '\n', '\r']);
        let lower = rest.to_ascii_lowercase();
        if (lower.starts_with("use image 1")
            || lower.starts_with("edit image 1")
            || lower.starts_with("image 1 is "))
            && let Some(pos) = rest.find([';', '.', '\n', ',', ':'])
        {
            let tail = rest[pos + 1..].trim_start();
            if !tail.is_empty() {
                rest = tail;
                continue;
            }
        }

        if (lower.starts_with("do not copy")
            || lower.starts_with("do not draw")
            || lower.starts_with("never copy")
            || lower.starts_with("never draw"))
            && let Some(pos) = rest.find([';', '.', '\n'])
        {
            let tail = rest[pos + 1..].trim_start();
            if !tail.is_empty() {
                rest = tail;
                continue;
            }
        }

        if (lower.starts_with("inside the ")
            || lower.starts_with("in the ")
            || lower.starts_with("in image "))
            && let Some(pos) = rest.find([',', ':', ';'])
            && pos <= 48
        {
            let tail = rest[pos + 1..].trim_start();
            if !tail.is_empty() {
                rest = tail;
                continue;
            }
        }

        break;
    }

    rest
}

/// A file name from what the call gave, else the prompt's first words.
pub(super) fn file_name(name: Option<&str>, prompt: &str) -> String {
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        return name.to_owned();
    }

    let cleaned = strip_edit_preamble(prompt);
    let source = if cleaned.is_empty() { prompt } else { cleaned };
    let words: Vec<String> = source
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    prompt: String,
    model: Option<String>,
    #[serde(default)]
    images: Vec<Picture>,
    #[serde(default)]
    edit_boxes: Vec<EditBox>,
    #[serde(default)]
    edit_polygons: Vec<EditPolygon>,
    #[serde(default)]
    crop_edit: bool,
    #[serde(default)]
    expand_padding: Option<ExpandPadding>,
    mask: Option<Picture>,
    markup: Option<Picture>,
    aspect_ratio: Option<String>,
    size: Option<String>,
    quality: Option<String>,
    style: Option<String>,
    output_format: Option<ImageOutputFormat>,
    name: Option<String>,
}

impl ImageArgs {
    fn validate_crop(&self) -> Result<(), &'static str> {
        if self.edit_boxes.is_empty() {
            return Err("crop_edit requires edit_boxes.");
        }

        if !(1..=2).contains(&self.images.len()) {
            return Err("crop_edit takes a clean base and at most one aligned guide in images.");
        }

        if self.mask.is_some()
            || self.markup.is_some()
            || self.aspect_ratio.is_some()
            || self.style.is_some()
        {
            return Err("Omit mask, markup, aspect_ratio and style for crop_edit.");
        }

        if self
            .size
            .as_deref()
            .is_some_and(|size| !crop::valid_size(size))
        {
            return Err(
                "Give crop_edit a size such as 1K, 2K, 4K or 1024x1024 (at most 8192 per side and 16777216 pixels).",
            );
        }

        Ok(())
    }
}

struct ImageTool {
    media: Arc<Media>,
    approved: Approved,
}

#[async_trait]
impl Tool for ImageTool {
    fn name(&self) -> &str {
        IMAGE
    }

    fn description(&self) -> &str {
        "Create a new picture from a description, optionally guided by up to 4 style or subject \
         reference pictures in `images` (referred to in `prompt` as `image 1`, `image 2`, ...). \
         To modify an existing picture, lock pixels, crop-edit, outpaint, or remove/replace \
         objects, find and call image_edit (and image_locate to detect target coordinates). \
         The user sees the result in the chat, so do not send it again; its file id lets you \
         edit it further. One picture per call. Unless it runs on the Grok plan, the user sees a \
         card with the model and cost, and it runs once they allow it."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "minLength": 1, "description": "What the new picture shows: subject, composition, lighting and style; when `images` are given, refer to them in order as `image 1`, `image 2`, ..." },
                "images": { "type": "array", "maxItems": 4, "items": input::schema("A reference picture that guides style or subject"), "description": "Optional reference pictures (`image 1`, `image 2`, ...) that guide style or subject when generating a new picture" },
                "model": { "type": "string", "description": "As service:model (for example openrouter:google/gemini-3.1-flash-image-preview or fal:fal-ai/flux-2). Leave out for the default; pass it whenever the user specifies a model" },
                "aspect_ratio": { "type": "string", "description": "Such as 1:1, 16:9 or 9:16" },
                "size": { "type": "string", "description": "Such as 1024x1024 or 2K, where the model takes one" },
                "quality": { "type": "string", "description": "Quality tier such as standard, hd or high, where the model takes one" },
                "style": { "type": "string", "description": "Style preset for a new picture, such as natural or vivid, where the model takes one" },
                "output_format": { "type": "string", "enum": ["png", "jpeg", "webp"], "description": "Output image format, where the model takes one" },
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

        if let Some(padding) = args.expand_padding {
            if let Err(reason) = crop::validate_expand_padding(padding, args.crop_edit) {
                return Ok(ToolResult::failure(id, reason));
            }

            if args.images.is_empty() {
                return Ok(ToolResult::failure(
                    id,
                    "expand_padding requires a base picture in `images`.",
                ));
            }
        }

        if args.crop_edit
            && let Err(reason) = args.validate_crop()
        {
            return Ok(ToolResult::failure(id, reason));
        }

        if !args.edit_boxes.is_empty() {
            if args.images.is_empty() {
                return Ok(ToolResult::failure(
                    id,
                    "edit_boxes requires at least one base picture in `images`.",
                ));
            }

            if let Err(reason) = validate_edit_boxes(&args.edit_boxes) {
                return Ok(ToolResult::failure(id, reason));
            }
        }

        if !args.edit_polygons.is_empty() {
            if args.images.is_empty() {
                return Ok(ToolResult::failure(
                    id,
                    "edit_polygons requires at least one base picture in `images`.",
                ));
            }

            if let Err(reason) = validate_edit_polygons(&args.edit_polygons) {
                return Ok(ToolResult::failure(id, reason));
            }
        }

        if args.mask.is_some() && args.markup.is_some() {
            return Ok(ToolResult::failure(id, "Choose either mask or markup."));
        }

        if (args.mask.is_some() || args.markup.is_some()) && args.images.is_empty() {
            return Ok(ToolResult::failure(
                id,
                "A mask or markup requires a base picture in `images`.",
            ));
        }

        let making = match args.images.is_empty() {
            true => Making::Picture,
            false => Making::Edit,
        };
        let picked = match self.media.services.pick(args.model.as_deref(), making) {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        let profile = ImageEditProfile::for_model(&picked.client.provider(), &picked.model);
        if args.markup.is_some() && !profile.supports_markup {
            return Ok(ToolResult::failure(
                id,
                "This model does not support markup. Use a marked guide copy as image 2.",
            ));
        }
        let loaded = match self.media.load_all(&args.images).await {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let overlay = match args.mask.as_ref().or(args.markup.as_ref()) {
            Some(picture) => match self.media.load(picture).await {
                Ok(url) => {
                    if !url.starts_with("data:image/png;") {
                        return Ok(ToolResult::failure(
                            id,
                            "The mask or markup must be a PNG picture.",
                        ));
                    }

                    Some(url)
                }
                Err(reason) => return Ok(ToolResult::failure(id, reason)),
            },
            None => None,
        };
        let (mask, markup) = if args.markup.is_some() {
            (None, overlay)
        } else {
            (overlay, None)
        };
        let locked_pixels = !args.edit_boxes.is_empty()
            || !args.edit_polygons.is_empty()
            || args.expand_padding.is_some();
        let saved_crop = args.crop_edit;
        let saved_boxes = args.edit_boxes.clone();
        let saved_polygons = args.edit_polygons.clone();
        let saved_expand = args.expand_padding;
        let saved_size = args.size.clone();
        let requested_format = args.output_format;
        let sources: Vec<Picture> = loaded.iter().map(|pic| pic.source.clone()).collect();
        let images: Vec<String> = loaded.into_iter().map(|pic| pic.url).collect();
        let base_encoding = images
            .first()
            .map(|url| crop::BaseEncoding::from_data_url(url))
            .unwrap_or_default();
        let saved_prompt = args.prompt.clone();
        let requires_png = picked.service == super::services::Service::OpenAi
            && picked.model.to_ascii_lowercase().contains("dall-e-2");
        let (params, spec) = if images.is_empty() {
            (
                None,
                crop::ModelInputSpec::from_model(
                    &picked.client.provider(),
                    &picked.model,
                    None,
                    None,
                ),
            )
        } else {
            self.media.services.image_parameters_and_spec(&picked).await
        };
        // Server owns both crop compositing and feathered pixel-lock compositing so original
        // JPEG compression, subsampling, metadata and untouched native YCbCr pixels are kept.
        let (images, effective_prompt, adapted_aspect, post) = if args.crop_edit {
            let single_only = spec.max_images == Some(1) && images.len() > 1;
            let model = crop::TileModel {
                provider: picked.client.provider(),
                model: picked.model.clone(),
                max_images: spec.max_images,
                parameters: params,
            };
            let req_prompt = if single_only {
                crop::adapt_prompt_for_single_image(&args.prompt)
            } else {
                args.prompt
            };
            match run_image_work(move || Crop::prepare(images, args.edit_boxes, &model)).await? {
                Ok((images, crop)) => (images, req_prompt, None, PostComposite::Crop(crop)),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else if let Some(padding) = args.expand_padding {
            let prompt_in = args.prompt;
            let spec_cl = spec.clone();
            match run_image_work(move || {
                ExpandedCanvas::prepare(images, padding, &prompt_in, &spec_cl, requires_png)
            })
            .await?
            {
                Ok((adapted, expanded)) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Expanded(expanded, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else if !args.edit_boxes.is_empty() || !args.edit_polygons.is_empty() {
            let base_url = images.first().cloned().unwrap_or_default();
            let boxes = args.edit_boxes;
            let polygons = args.edit_polygons;
            let prompt_in = args.prompt;
            let spec_cl = spec.clone();
            match run_image_work(move || {
                let locked = LockedBoxes::prepare(&base_url, boxes, polygons)?;
                let adapted =
                    crop::adapt_input_references(images, &prompt_in, &spec_cl, requires_png)?;
                anyhow::Ok((adapted, locked))
            })
            .await?
            {
                Ok((adapted, locked)) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Locked(locked, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else if !images.is_empty() {
            let prompt_in = args.prompt;
            let spec_cl = spec.clone();
            match run_image_work(move || {
                crop::adapt_input_references(images, &prompt_in, &spec_cl, requires_png)
            })
            .await?
            {
                Ok(adapted) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Normalize(base_encoding, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else {
            (
                images,
                args.prompt,
                None,
                PostComposite::Normalize(base_encoding, None),
            )
        };

        let sends = sources.len() + usize::from(mask.is_some() || markup.is_some());
        let bill = match sources.is_empty() {
            true => Bill::Picture {
                prompt: &saved_prompt,
                sends,
            },
            false => Bill::Edit {
                prompt: &saved_prompt,
                sends,
            },
        };

        if let Some(card) = consent::hold(
            &self.media.services,
            &self.approved,
            IMAGE,
            &ctx,
            &picked,
            bill,
        )
        .await
        {
            return Ok(card);
        }

        let name = file_name(args.name.as_deref(), &saved_prompt);
        let stream = if images.is_empty() {
            picked.client.generate_image(ImageGenRequest {
                model: picked.model.clone(),
                prompt: effective_prompt,
                size: args.size,
                aspect_ratio: args.aspect_ratio,
                quality: args.quality,
                style: args.style,
                n: None,
                input_references: Vec::new(),
                output_format: requested_format,
            })
        } else {
            let effective_resolution =
                spec.adapt_resolution(args.size.as_deref(), profile.supports_resolution);
            let effective_aspect = args
                .aspect_ratio
                .or(adapted_aspect)
                .filter(|_| profile.supports_aspect_ratio);
            picked.client.edit_image_with_options(
                ImageEditRequest {
                    model: picked.model.clone(),
                    prompt: effective_prompt,
                    images,
                    resolution: effective_resolution,
                    aspect_ratio: effective_aspect,
                    quality: args.quality.filter(|_| profile.supports_quality),
                    mask,
                    output_format: requested_format.filter(|_| profile.supports_output_format),
                    edit_boxes: Vec::new(),
                },
                ImageEditOptions {
                    markup,
                    ..Default::default()
                },
            )
        };

        let made = async {
            let mut made = first_file(stream, &ctx).await?;
            if made.cost.is_none() {
                let dims = crop::dimensions(&made.data);
                made.cost = self.media.services.estimate_image_cost(&picked, dims).await;
            }
            let made = run_image_work(move || post.apply(made, requested_format)).await??;
            let mut output = self.media.keep(made, &name, &picked).await?;
            output["prompt"] = json!(saved_prompt);

            if !sources.is_empty() {
                output["sources"] = json!(sources);
                let source_files = self.media.resolve_source_files(&sources).await;
                if !source_files.is_empty() {
                    output["source_files"] = json!(source_files);
                }
            }

            if locked_pixels {
                output["locked_pixels"] = json!(true);
                if !saved_boxes.is_empty() {
                    output["edit_boxes"] = json!(saved_boxes);
                }
                if !saved_polygons.is_empty() {
                    output["edit_polygons"] = json!(saved_polygons);
                }
            }

            if let Some(expand_padding) = saved_expand {
                output["expand_padding"] = json!(expand_padding);
            }

            if saved_crop {
                output["crop_edit"] = json!(true);
            }

            if let Some(size) = saved_size {
                output["size"] = json!(size);
            }

            anyhow::Ok(output)
        };
        Ok(match made.await {
            Ok(output) => ToolResult::success(id, output.to_string()),
            Err(error) => failed(id, &picked, &error),
        })
    }
}

fn edit_boxes_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_EDIT_BOXES,
        "description": "Normalized 0..1000 boxes on `image` whose interiors may change (pass `edit_boxes` directly from `image_locate`). Edges are exact for `crop_edit` and feathered otherwise.",
        "items": {
            "type": "object",
            "properties": {
                "ymin": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE },
                "xmin": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE },
                "ymax": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE },
                "xmax": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE }
            },
            "required": ["ymin", "xmin", "ymax", "xmax"],
            "additionalProperties": false
        }
    })
}

fn edit_polygons_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_EDIT_POLYGONS,
        "description": "Normalized 0..1000 closed polygons on `image` whose feathered interiors may change while pixels outside stay locked",
        "items": {
            "type": "object",
            "properties": {
                "points": {
                    "type": "array",
                    "minItems": MIN_EDIT_POLYGON_POINTS,
                    "maxItems": MAX_EDIT_POLYGON_POINTS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE },
                            "y": { "type": "integer", "minimum": 0, "maximum": EDIT_BOX_SCALE }
                        },
                        "required": ["x", "y"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["points"],
            "additionalProperties": false
        }
    })
}

fn expand_padding_schema() -> Value {
    json!({
        "type": "object",
        "description": "Normalized 0..2000 expansion margins (in thousandths of `image`'s width and height) to outpaint around `image` while keeping interior pixels locked. Do not combine with `crop_edit`.",
        "properties": {
            "top": { "type": "integer", "minimum": 0, "maximum": crop::MAX_EXPAND_PADDING },
            "right": { "type": "integer", "minimum": 0, "maximum": crop::MAX_EXPAND_PADDING },
            "bottom": { "type": "integer", "minimum": 0, "maximum": crop::MAX_EXPAND_PADDING },
            "left": { "type": "integer", "minimum": 0, "maximum": crop::MAX_EXPAND_PADDING }
        },
        "required": ["top", "right", "bottom", "left"],
        "additionalProperties": false
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageEditArgs {
    image: Picture,
    prompt: String,
    #[serde(default)]
    edit_boxes: Vec<EditBox>,
    #[serde(default)]
    edit_polygons: Vec<EditPolygon>,
    #[serde(default)]
    crop_edit: bool,
    #[serde(default)]
    expand_padding: Option<ExpandPadding>,
    guide_image: Option<Picture>,
    reference_image: Option<Picture>,
    mask: Option<Picture>,
    markup: Option<Picture>,
    model: Option<String>,
    size: Option<String>,
    quality: Option<String>,
    output_format: Option<ImageOutputFormat>,
    name: Option<String>,
}

struct ImageEditTool {
    media: Arc<Media>,
    approved: Approved,
}

#[async_trait]
impl Tool for ImageEditTool {
    fn name(&self) -> &str {
        EDIT
    }

    fn description(&self) -> &str {
        "Edit an existing picture: remove or replace objects, retouch local regions, crop-edit, \
         or outpaint margins while locking untouched pixels. For local edits, call `image_locate` \
         first to find normalized `0..1000` `edit_boxes`, then pass `image` and `edit_boxes` \
         here: `crop_edit: false` (default, \"Lock rest\" in the editor) sends the full frame \
         while locking unmarked pixels, and `crop_edit: true` (\"Crop\" in the editor) zooms \
         into a tight local patch for fine details. When `edit_boxes` or `edit_polygons` are \
         passed without `guide_image`, the server renders the red Set-of-Mark guide overlay \
         (`image 2`) and grounds the edit prompt automatically, so write `prompt` as a direct \
         human-readable instruction. The user sees the result in the chat, so do not send it \
         again; its file id lets you chain further edits. Unless it runs on the Grok plan, the user \
         sees a card with the model and cost, and it runs once they allow it."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "image": input::schema("The base picture to edit (pass `image` from image_locate or `{\"file_id\": ...}` / `{\"attached\": 1}`)"),
                "prompt": {
                    "type": "string",
                    "minLength": 1,
                    "description": "What to change in the picture (for example \"Remove the tattoo on the wrist, leaving natural skin texture and lighting\")"
                },
                "edit_boxes": edit_boxes_schema(),
                "edit_polygons": edit_polygons_schema(),
                "crop_edit": {
                    "type": "boolean",
                    "default": false,
                    "description": "Set `false` (default, \"Lock rest\") to send the full picture for scene context while locking outside pixels; set `true` (\"Crop\") to crop tightly around `edit_boxes` so the edit model zooms into small details and outside pixels stay bit-exact. Requires `edit_boxes`; omit `expand_padding`, `mask` and `markup`."
                },
                "expand_padding": expand_padding_schema(),
                "guide_image": input::schema("Optional color-marked guide copy aligned with `image` when already drawn; omit to let the server draw red outlines from `edit_boxes` and `edit_polygons`"),
                "reference_image": input::schema("Optional secondary picture that guides style or subject"),
                "mask": input::schema("Optional PNG mask for a model that supports masks. Use without markup."),
                "markup": input::schema("Optional transparent PNG overlay matching `image` for markup-capable editors. Never pass a full marked guide copy here. Use without mask."),
                "model": {
                    "type": "string",
                    "description": "As service:model (from an @model mention or `media_models` with `makes: \"picture_edit\"`). Leave out for the default edit model."
                },
                "size": {
                    "type": "string",
                    "description": "Such as 1K, 2K, 4K or 1024x1024, where the model takes one"
                },
                "quality": {
                    "type": "string",
                    "description": "Quality tier such as standard, hd or high, where the model takes one"
                },
                "output_format": {
                    "type": "string",
                    "enum": ["png", "jpeg", "webp"],
                    "description": "Output image format; defaults to the base picture's format. Leave unset for JPEG/WebP photos so local edits preserve compact JPEG/WebP encoding instead of huge PNGs; only set \"png\" when transparency is needed."
                },
                "name": {
                    "type": "string",
                    "maxLength": 100,
                    "description": "A short file name; from the prompt when left out"
                }
            },
            "required": ["image", "prompt"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(PICTURE_SECS)
    }

    fn humanize(&self, _args: &Value) -> String {
        "Editing a picture…".into()
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: ImageEditArgs = match ctx.parse_args(EDIT) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let saved_prompt = args.prompt.trim().to_owned();
        if saved_prompt.is_empty() {
            return Ok(ToolResult::failure(id, "The edit prompt is empty."));
        }

        if let Some(padding) = args.expand_padding
            && let Err(reason) = crop::validate_expand_padding(padding, args.crop_edit)
        {
            return Ok(ToolResult::failure(id, reason));
        }

        if args.crop_edit {
            if args.edit_boxes.is_empty() {
                return Ok(ToolResult::failure(id, "crop_edit requires edit_boxes."));
            }
            if args.mask.is_some() || args.markup.is_some() {
                return Ok(ToolResult::failure(
                    id,
                    "Omit mask and markup for crop_edit.",
                ));
            }
            if args
                .size
                .as_deref()
                .is_some_and(|size| !crop::valid_size(size))
            {
                return Ok(ToolResult::failure(
                    id,
                    "Give crop_edit a size such as 1K, 2K, 4K or 1024x1024 (at most 8192 per side and 16777216 pixels).",
                ));
            }
        }

        if !args.edit_boxes.is_empty()
            && let Err(reason) = validate_edit_boxes(&args.edit_boxes)
        {
            return Ok(ToolResult::failure(id, reason));
        }

        if !args.edit_polygons.is_empty()
            && let Err(reason) = validate_edit_polygons(&args.edit_polygons)
        {
            return Ok(ToolResult::failure(id, reason));
        }

        if args.mask.is_some() && args.markup.is_some() {
            return Ok(ToolResult::failure(id, "Choose either mask or markup."));
        }

        let picked = match self
            .media
            .services
            .pick(args.model.as_deref(), Making::Edit)
        {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        let profile = ImageEditProfile::for_model(&picked.client.provider(), &picked.model);
        if args.markup.is_some() && !profile.supports_markup {
            return Ok(ToolResult::failure(
                id,
                "This model does not support markup. Pass edit_boxes, edit_polygons, or guide_image instead.",
            ));
        }

        let base_loaded = match input::load(
            &self.media.user,
            self.media.chat,
            &self.media.sent,
            &args.image,
        )
        .await
        {
            Ok(pic) => pic,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let guide_loaded = match &args.guide_image {
            Some(pic) => {
                match input::load(&self.media.user, self.media.chat, &self.media.sent, pic).await {
                    Ok(loaded) => Some(loaded),
                    Err(reason) => return Ok(ToolResult::failure(id, reason)),
                }
            }
            None => None,
        };

        let reference_loaded = match &args.reference_image {
            Some(pic) => {
                match input::load(&self.media.user, self.media.chat, &self.media.sent, pic).await {
                    Ok(loaded) => Some(loaded),
                    Err(reason) => return Ok(ToolResult::failure(id, reason)),
                }
            }
            None => None,
        };

        let overlay = match args.mask.as_ref().or(args.markup.as_ref()) {
            Some(picture) => match self.media.load(picture).await {
                Ok(url) => {
                    if !url.starts_with("data:image/png;") {
                        return Ok(ToolResult::failure(
                            id,
                            "The mask or markup must be a PNG picture.",
                        ));
                    }
                    Some(url)
                }
                Err(reason) => return Ok(ToolResult::failure(id, reason)),
            },
            None => None,
        };
        let (mask, markup) = if args.markup.is_some() {
            (None, overlay)
        } else {
            (overlay, None)
        };

        let locked_pixels = !args.edit_boxes.is_empty()
            || !args.edit_polygons.is_empty()
            || args.expand_padding.is_some();
        let saved_crop = args.crop_edit;
        let saved_boxes = args.edit_boxes.clone();
        let saved_polygons = args.edit_polygons.clone();
        let saved_expand = args.expand_padding;
        let saved_size = args.size.clone();
        let requested_format = args.output_format;

        let mut sources = vec![base_loaded.source];
        if let Some(guide) = &guide_loaded {
            sources.push(guide.source.clone());
        }
        if let Some(reference) = &reference_loaded {
            sources.push(reference.source.clone());
        }

        let base_url = base_loaded.url;
        let manual_guide_url = guide_loaded.map(|g| g.url);
        let reference_url = reference_loaded.map(|r| r.url);
        let base_encoding = crop::BaseEncoding::from_data_url(&base_url);
        let requires_png = picked.service == super::services::Service::OpenAi
            && picked.model.to_ascii_lowercase().contains("dall-e-2");
        let (params, spec) = self.media.services.image_parameters_and_spec(&picked).await;

        let auto_guide = manual_guide_url.is_none()
            && args.expand_padding.is_none()
            && (!args.edit_boxes.is_empty() || !args.edit_polygons.is_empty());

        let (images, effective_prompt, adapted_aspect, post) = if args.crop_edit {
            let has_guide = manual_guide_url.is_some() || auto_guide;
            let single_only = spec.max_images == Some(1)
                && (1 + usize::from(has_guide) + usize::from(reference_url.is_some())) > 1;
            let model = crop::TileModel {
                provider: picked.client.provider(),
                model: picked.model.clone(),
                max_images: spec.max_images,
                parameters: params,
            };
            let max_imgs = spec.max_images;
            let req_prompt = if auto_guide {
                crop::wrap_server_guide_prompt(
                    &saved_prompt,
                    &saved_boxes,
                    &saved_polygons,
                    true,
                    spec.max_images == Some(1),
                )
            } else if single_only {
                crop::adapt_prompt_for_single_image(&saved_prompt)
            } else {
                saved_prompt.clone()
            };
            let boxes = args.edit_boxes;
            let polygons = args.edit_polygons;
            match run_image_work(move || {
                let mut pair = vec![base_url.clone()];
                if let Some(guide) = manual_guide_url {
                    pair.push(guide);
                } else if auto_guide && model.max_images != Some(1) {
                    pair.push(crop::render_server_guide_overlay(
                        &base_url, &boxes, &polygons,
                    )?);
                }
                let (mut crops, crop) = Crop::prepare(pair, boxes, &model)?;
                if let Some(url) = reference_url {
                    let can_add = max_imgs.is_none_or(|limit| crops.len() < limit as usize);
                    if can_add {
                        crops.extend(crop::fit_input_references(vec![url])?);
                    }
                }
                anyhow::Ok((crops, crop))
            })
            .await?
            {
                Ok((images, crop)) => (images, req_prompt, None, PostComposite::Crop(crop)),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else if let Some(padding) = args.expand_padding {
            let prompt_in = saved_prompt.clone();
            let spec_cl = spec.clone();
            match run_image_work(move || {
                let mut refs = vec![base_url];
                if let Some(url) = reference_url {
                    refs.push(url);
                }
                ExpandedCanvas::prepare(refs, padding, &prompt_in, &spec_cl, requires_png)
            })
            .await?
            {
                Ok((adapted, expanded)) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Expanded(expanded, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else if !args.edit_boxes.is_empty() || !args.edit_polygons.is_empty() {
            let boxes = args.edit_boxes;
            let polygons = args.edit_polygons;
            let prompt_in = if auto_guide {
                crop::wrap_server_guide_prompt(
                    &saved_prompt,
                    &boxes,
                    &polygons,
                    false,
                    spec.max_images == Some(1),
                )
            } else {
                saved_prompt.clone()
            };
            let spec_cl = spec.clone();
            match run_image_work(move || {
                let mut refs = vec![base_url.clone()];
                if let Some(guide) = manual_guide_url {
                    refs.push(guide);
                } else if auto_guide && spec_cl.max_images != Some(1) {
                    refs.push(crop::render_server_guide_overlay(
                        &base_url, &boxes, &polygons,
                    )?);
                }
                if let Some(url) = reference_url {
                    refs.push(url);
                }
                let locked = LockedBoxes::prepare(&base_url, boxes, polygons)?;
                let adapted =
                    crop::adapt_input_references(refs, &prompt_in, &spec_cl, requires_png)?;
                anyhow::Ok((adapted, locked))
            })
            .await?
            {
                Ok((adapted, locked)) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Locked(locked, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        } else {
            let prompt_in = saved_prompt.clone();
            let spec_cl = spec.clone();
            match run_image_work(move || {
                let mut refs = vec![base_url];
                if let Some(guide) = manual_guide_url {
                    refs.push(guide);
                }
                if let Some(url) = reference_url {
                    refs.push(url);
                }
                crop::adapt_input_references(refs, &prompt_in, &spec_cl, requires_png)
            })
            .await?
            {
                Ok(adapted) => (
                    adapted.images,
                    adapted.prompt,
                    adapted.aspect_ratio,
                    PostComposite::Normalize(base_encoding, adapted.pad),
                ),
                Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
            }
        };

        let sends = 1
            + usize::from(args.guide_image.is_some())
            + usize::from(args.reference_image.is_some())
            + usize::from(mask.is_some() || markup.is_some());
        let bill = Bill::Edit {
            prompt: &saved_prompt,
            sends,
        };

        if let Some(card) = consent::hold(
            &self.media.services,
            &self.approved,
            EDIT,
            &ctx,
            &picked,
            bill,
        )
        .await
        {
            return Ok(card);
        }

        let name = file_name(args.name.as_deref(), &saved_prompt);
        let effective_resolution =
            spec.adapt_resolution(args.size.as_deref(), profile.supports_resolution);
        let effective_aspect = adapted_aspect.filter(|_| profile.supports_aspect_ratio);
        let stream = picked.client.edit_image_with_options(
            ImageEditRequest {
                model: picked.model.clone(),
                prompt: effective_prompt,
                images,
                resolution: effective_resolution,
                aspect_ratio: effective_aspect,
                quality: args.quality.filter(|_| profile.supports_quality),
                mask,
                output_format: requested_format.filter(|_| profile.supports_output_format),
                edit_boxes: Vec::new(),
            },
            ImageEditOptions {
                markup,
                ..Default::default()
            },
        );

        let made = async {
            let mut made = first_file(stream, &ctx).await?;
            if made.cost.is_none() {
                let dims = crop::dimensions(&made.data);
                made.cost = self.media.services.estimate_image_cost(&picked, dims).await;
            }
            let made = run_image_work(move || post.apply(made, requested_format)).await??;
            let mut output = self.media.keep(made, &name, &picked).await?;
            output["prompt"] = json!(saved_prompt);
            output["sources"] = json!(sources);
            let source_files = self.media.resolve_source_files(&sources).await;
            if !source_files.is_empty() {
                output["source_files"] = json!(source_files);
            }

            if locked_pixels {
                output["locked_pixels"] = json!(true);
                if !saved_boxes.is_empty() {
                    output["edit_boxes"] = json!(saved_boxes);
                }
                if !saved_polygons.is_empty() {
                    output["edit_polygons"] = json!(saved_polygons);
                }
            }

            if let Some(expand_padding) = saved_expand {
                output["expand_padding"] = json!(expand_padding);
            }

            if saved_crop {
                output["crop_edit"] = json!(true);
            }

            if let Some(size) = saved_size {
                output["size"] = json!(size);
            }

            anyhow::Ok(output)
        };
        Ok(match made.await {
            Ok(output) => ToolResult::success(id, output.to_string()),
            Err(error) => failed(id, &picked, &error),
        })
    }
}

enum PostComposite {
    Crop(Crop),
    Expanded(ExpandedCanvas, Option<crop::AdaptedPad>),
    Locked(LockedBoxes, Option<crop::AdaptedPad>),
    Normalize(crop::BaseEncoding, Option<crop::AdaptedPad>),
}

impl PostComposite {
    fn apply(self, made: Made, requested: Option<ImageOutputFormat>) -> Result<Made> {
        match self {
            Self::Crop(crop) => crop.composite(made, requested),
            Self::Expanded(expanded, pad) => {
                let made = match pad {
                    Some(pad) => pad.unpad(made)?,
                    None => made,
                };
                expanded.composite(made, requested)
            }
            Self::Locked(locked, pad) => {
                let made = match pad {
                    Some(pad) => pad.unpad(made)?,
                    None => made,
                };
                locked.composite(made, requested)
            }
            Self::Normalize(base, pad) => {
                let made = match pad {
                    Some(pad) => pad.unpad(made)?,
                    None => made,
                };
                crop::normalize_output(made, base, requested)
            }
        }
    }
}

/// Parameters for a direct `EditImage` request from the app's image editor.
pub(crate) struct DirectImageEdit {
    pub(crate) base_file_id: Option<String>,
    pub(crate) guide_attached: bool,
    pub(crate) reference_file_id: Option<String>,
    pub(crate) reference_sent_place: Option<usize>,
    pub(crate) reference_user_place: Option<usize>,
    pub(crate) prompt: String,
    pub(crate) model: Option<String>,
    pub(crate) size: Option<String>,
    pub(crate) edit_boxes: Vec<EditBox>,
    pub(crate) edit_polygons: Vec<EditPolygon>,
    pub(crate) crop_edit: bool,
    pub(crate) expand_padding: Option<ExpandPadding>,
    pub(crate) name: Option<String>,
}

/// Outcome of a direct `EditImage` request before saving a chat turn.
pub(crate) enum DirectEditOutcome {
    Saved {
        file: FileRef,
        model: String,
        cost_usd: Option<String>,
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        total_tokens: Option<u64>,
        tool_arguments: Value,
        tool_output: Value,
    },
    Failed(ImageEditFailure),
    Cancelled,
}

/// Runs an image edit directly against the picked media service without invoking the chat LLM.
pub(crate) async fn run_direct_edit(
    media: &Media,
    req: DirectImageEdit,
    cancel: &CancellationToken,
) -> Result<DirectEditOutcome, String> {
    let prompt = req.prompt.trim().to_owned();
    if prompt.is_empty() {
        return Err("The edit prompt is empty.".into());
    }

    if let Some(padding) = req.expand_padding {
        crop::validate_expand_padding(padding, req.crop_edit)?;
    }

    if !req.edit_boxes.is_empty() {
        validate_edit_boxes(&req.edit_boxes)?;
    }

    if !req.edit_polygons.is_empty() {
        validate_edit_polygons(&req.edit_polygons)?;
    }

    if req.crop_edit {
        if req.edit_boxes.is_empty() {
            return Err("crop_edit requires edit_boxes.".into());
        }

        if req
            .size
            .as_deref()
            .is_some_and(|size| !crop::valid_size(size))
        {
            return Err(
                "Give crop_edit a size such as 1K, 2K, 4K or 1024x1024 (at most 8192 per side and 16777216 pixels).".into(),
            );
        }
    }

    let (inputs, lineage_source) = match &req.base_file_id {
        Some(file_id) => {
            let mut list = vec![Picture::FileId(file_id.clone())];
            if req.guide_attached {
                list.push(Picture::Attached(1));
            }
            (list, Picture::FileId(file_id.clone()))
        }
        None => {
            let mut list = vec![Picture::Attached(1)];
            if req.guide_attached {
                list.push(Picture::Attached(2));
            }
            (list, Picture::Attached(1))
        }
    };

    let reference_for_load = req
        .reference_file_id
        .as_ref()
        .cloned()
        .map(Picture::FileId)
        .or_else(|| req.reference_sent_place.map(Picture::Attached));
    let reference_for_args = req
        .reference_file_id
        .map(Picture::FileId)
        .or_else(|| req.reference_user_place.map(Picture::Attached));

    let picked = media
        .services
        .pick(req.model.as_deref(), Making::Edit)
        .map_err(|error| format!("{error:#}"))?;
    let model_id = format!("{}:{}", picked.service.as_ref(), picked.model);
    let profile = ImageEditProfile::for_model(&picked.client.provider(), &picked.model);
    let loaded = media.load_all(&inputs).await?;
    let reference_url = match &reference_for_load {
        Some(pic) => Some(media.load(pic).await?),
        None => None,
    };
    let locked_pixels =
        !req.edit_boxes.is_empty() || !req.edit_polygons.is_empty() || req.expand_padding.is_some();
    let saved_crop = req.crop_edit;
    let saved_boxes = req.edit_boxes.clone();
    let saved_polygons = req.edit_polygons.clone();
    let saved_expand = req.expand_padding;
    let saved_size = req.size.clone();
    let mut file_sources: Vec<Picture> = loaded.iter().map(|pic| pic.source.clone()).collect();
    if let Some(ref_pic) = &reference_for_load {
        file_sources.push(ref_pic.clone());
    }
    let images: Vec<String> = loaded.into_iter().map(|pic| pic.url).collect();
    let base_encoding = images
        .first()
        .map(|url| crop::BaseEncoding::from_data_url(url))
        .unwrap_or_default();

    let mut arg_images = vec![lineage_source.clone()];
    if let Some(ref_pic) = reference_for_args {
        arg_images.push(ref_pic);
    }
    let mut tool_arguments = json!({
        "prompt": prompt,
        "model": model_id,
        "images": arg_images,
    });
    if let Some(size) = &req.size {
        tool_arguments["size"] = json!(size);
    }
    if req.crop_edit {
        tool_arguments["crop_edit"] = json!(true);
    }
    if !req.edit_boxes.is_empty() {
        tool_arguments["edit_boxes"] = json!(req.edit_boxes);
    }
    if !req.edit_polygons.is_empty() {
        tool_arguments["edit_polygons"] = json!(req.edit_polygons);
    }
    if locked_pixels {
        tool_arguments["locked_pixels"] = json!(true);
    }
    if let Some(expand_padding) = &req.expand_padding {
        tool_arguments["expand_padding"] = json!(expand_padding);
    }

    let requires_png = picked.service == super::services::Service::OpenAi
        && picked.model.to_ascii_lowercase().contains("dall-e-2");
    let (params, spec) = media.services.image_parameters_and_spec(&picked).await;
    let (images, effective_prompt, adapted_aspect, post) = if req.crop_edit {
        let single_only =
            spec.max_images == Some(1) && (images.len() + usize::from(reference_url.is_some())) > 1;
        let model = crop::TileModel {
            provider: picked.client.provider(),
            model: picked.model.clone(),
            max_images: spec.max_images,
            parameters: params,
        };
        let max_imgs = spec.max_images;
        let req_prompt = if single_only {
            crop::adapt_prompt_for_single_image(&prompt)
        } else {
            prompt.clone()
        };
        let boxes = req.edit_boxes;
        match run_image_work(move || {
            let (mut crops, crop) = Crop::prepare(images, boxes, &model)?;
            if let Some(url) = reference_url {
                let can_add = max_imgs.is_none_or(|limit| crops.len() < limit as usize);
                if can_add {
                    crops.extend(crop::fit_input_references(vec![url])?);
                }
            }
            anyhow::Ok((crops, crop))
        })
        .await
        .map_err(|error| format!("crop preparation failed: {error}"))?
        {
            Ok((images, crop)) => (images, req_prompt, None, PostComposite::Crop(crop)),
            Err(error) => return Err(format!("{error:#}")),
        }
    } else if let Some(padding) = req.expand_padding {
        let prompt_in = prompt.clone();
        let spec_cl = spec.clone();
        match run_image_work(move || {
            let mut refs = images;
            if let Some(url) = reference_url {
                refs.push(url);
            }
            ExpandedCanvas::prepare(refs, padding, &prompt_in, &spec_cl, requires_png)
        })
        .await
        .map_err(|error| format!("expand canvas preparation failed: {error}"))?
        {
            Ok((adapted, expanded)) => (
                adapted.images,
                adapted.prompt,
                adapted.aspect_ratio,
                PostComposite::Expanded(expanded, adapted.pad),
            ),
            Err(error) => return Err(format!("{error:#}")),
        }
    } else if !req.edit_boxes.is_empty() || !req.edit_polygons.is_empty() {
        let base_url = images.first().cloned().unwrap_or_default();
        let boxes = req.edit_boxes;
        let polygons = req.edit_polygons;
        let prompt_in = prompt.clone();
        let spec_cl = spec.clone();
        match run_image_work(move || {
            let locked = LockedBoxes::prepare(&base_url, boxes, polygons)?;
            let mut refs = images;
            if let Some(url) = reference_url {
                refs.push(url);
            }
            let adapted = crop::adapt_input_references(refs, &prompt_in, &spec_cl, requires_png)?;
            anyhow::Ok((adapted, locked))
        })
        .await
        .map_err(|error| format!("pixel lock preparation failed: {error}"))?
        {
            Ok((adapted, locked)) => (
                adapted.images,
                adapted.prompt,
                adapted.aspect_ratio,
                PostComposite::Locked(locked, adapted.pad),
            ),
            Err(error) => return Err(format!("{error:#}")),
        }
    } else {
        let prompt_in = prompt.clone();
        let spec_cl = spec.clone();
        match run_image_work(move || {
            let mut refs = images;
            if let Some(url) = reference_url {
                refs.push(url);
            }
            crop::adapt_input_references(refs, &prompt_in, &spec_cl, requires_png)
        })
        .await
        .map_err(|error| format!("reference preparation failed: {error}"))?
        {
            Ok(adapted) => (
                adapted.images,
                adapted.prompt,
                adapted.aspect_ratio,
                PostComposite::Normalize(base_encoding, adapted.pad),
            ),
            Err(error) => return Err(format!("{error:#}")),
        }
    };

    let name = file_name(req.name.as_deref(), &prompt);
    let effective_resolution =
        spec.adapt_resolution(req.size.as_deref(), profile.supports_resolution);
    let effective_aspect = adapted_aspect.filter(|_| profile.supports_aspect_ratio);
    let stream = picked.client.edit_image_with_options(
        ImageEditRequest {
            model: picked.model.clone(),
            prompt: effective_prompt,
            images,
            resolution: effective_resolution,
            aspect_ratio: effective_aspect,
            quality: None,
            mask: None,
            output_format: None,
            edit_boxes: Vec::new(),
        },
        ImageEditOptions::default(),
    );

    let execution = timeout(Duration::from_secs(PICTURE_SECS), async {
        let mut made = first_file_with(stream, cancel, |_| {}).await?;
        if made.cost.is_none() {
            let dims = crop::dimensions(&made.data);
            made.cost = media.services.estimate_image_cost(&picked, dims).await;
        }
        let cost_usd = made.cost.map(|cost| normalize_usd(cost).to_string());
        let input_tokens = made.input_tokens;
        let output_tokens = made.output_tokens;
        let total_tokens = made.total_tokens;
        let made = run_image_work(move || post.apply(made, None)).await??;
        let (file, mut output) = media.keep_with_ref(made, &name, &picked).await?;
        output["prompt"] = json!(prompt);
        output["sources"] = json!([lineage_source]);
        let source_files = media.resolve_source_files(&file_sources).await;
        if !source_files.is_empty() {
            output["source_files"] = json!(source_files);
        }
        if locked_pixels {
            output["locked_pixels"] = json!(true);
            if !saved_boxes.is_empty() {
                output["edit_boxes"] = json!(saved_boxes);
            }
            if !saved_polygons.is_empty() {
                output["edit_polygons"] = json!(saved_polygons);
            }
        }
        if let Some(expand_padding) = saved_expand {
            output["expand_padding"] = json!(expand_padding);
        }
        if saved_crop {
            output["crop_edit"] = json!(true);
        }
        if let Some(size) = saved_size {
            output["size"] = json!(size);
        }
        anyhow::Ok((
            file,
            cost_usd,
            input_tokens,
            output_tokens,
            total_tokens,
            output,
        ))
    })
    .await;

    if cancel.is_cancelled() {
        return Ok(DirectEditOutcome::Cancelled);
    }

    match execution {
        Ok(Ok((file, cost_usd, input_tokens, output_tokens, total_tokens, tool_output))) => {
            Ok(DirectEditOutcome::Saved {
                file,
                model: model_id,
                cost_usd,
                input_tokens,
                output_tokens,
                total_tokens,
                tool_arguments,
                tool_output,
            })
        }
        Ok(Err(error)) => Ok(DirectEditOutcome::Failed(classify_failure(&picked, &error))),
        Err(_) => Ok(DirectEditOutcome::Failed(ImageEditFailure {
            service: picked.service.name().to_owned(),
            model: model_id,
            refusal: false,
            message: format!(
                "{} timed out after {} minutes with {}.",
                picked.service.name(),
                PICTURE_SECS / 60,
                picked.model
            ),
        })),
    }
}

fn classify_failure(picked: &Picked, error: &anyhow::Error) -> ImageEditFailure {
    let raw = format!("{error:#}");
    let lower = raw.to_ascii_lowercase();
    let refusal = lower.contains("returned no image")
        || lower.contains("returned no file")
        || lower.contains("content filter")
        || lower.contains("content_filter")
        || lower.contains("safety")
        || lower.contains("prohibited")
        || lower.contains("moderation")
        || lower.contains("policy")
        || lower.contains("refused")
        || lower.contains("blocked")
        || lower.contains("nsfw")
        || lower.contains("returned text instead of");
    let model = format!("{}:{}", picked.service.as_ref(), picked.model);
    let message = if refusal {
        format!(
            "{} on {} refused this edit ({raw}).",
            picked.model,
            picked.service.name()
        )
    } else {
        format!(
            "{} could not edit the image with {}: {raw}",
            picked.service.name(),
            picked.model
        )
    };
    ImageEditFailure {
        service: picked.service.name().to_owned(),
        model,
        refusal,
        message,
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
    #[serde(default)]
    audio: Vec<String>,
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

    let sent: Vec<String> = [(pictures, "picture"), (args.audio.len(), "audio file")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| match count {
            1 => format!("1 {what}"),
            n => format!("{n} {what}s"),
        })
        .collect();

    if !sent.is_empty() {
        fields.push(field(
            "Sends",
            format!("{} from this chat", sent.join(" and ")),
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
                "audio": { "type": "array", "items": { "type": "string" }, "description": "Ids of audio files kept in this chat, for the video to use, where the model takes them" },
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
        let making = video_making(
            args.first_frame.is_some(),
            args.last_frame.is_some(),
            !args.references.is_empty(),
        );
        let picked = match self.media.services.pick(args.model.as_deref(), making) {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        // Read before asking, so the user never allows a call that cannot run.
        let mut audio_references = Vec::with_capacity(args.audio.len());

        for file_id in &args.audio {
            match self.media.load_audio(file_id).await {
                Ok(url) => audio_references.push(url),
                Err(reason) => return Ok(ToolResult::failure(id, reason)),
            }
        }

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

        let mut request = VideoGenRequest {
            model: picked.model.clone(),
            description: args.prompt.clone(),
            resolution: args.resolution.clone(),
            aspect_ratio: args.aspect_ratio.clone(),
            duration: args.seconds,
            generate_audio: args.sound,
            frame_images,
            input_references,
            video_references: Vec::new(),
            audio_references,
        };
        // Before the card, so it names and prices the endpoint that runs.
        let picked = match self.media.services.route_video(picked, &request).await {
            Ok(picked) => picked,
            Err(error) => return Ok(ToolResult::failure(id, format!("{error:#}"))),
        };
        request.model.clone_from(&picked.model);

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
        let priced = request.clone();
        let stream = picked.client.generate_video(request);
        let made = async {
            let made = first_file(stream, &ctx).await?;
            let billed = made.cost.is_some();
            let mut output = self.media.keep(made, &name, &picked).await?;

            // For a service that bills without saying how much.
            if !billed && let Some(estimate) = self.media.services.price(&picked, &priced).await {
                output["estimated_cost_usd"] = json!(normalize_usd(estimate).to_string());
            }

            anyhow::Ok(output)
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

impl Kind {
    fn listing(self) -> (Making, ModelCategory) {
        match self {
            Self::Picture => (Making::Picture, ModelCategory::ImageGeneration),
            Self::PictureEdit => (Making::Edit, ModelCategory::ImageEditing),
            Self::Video => (Making::Video, ModelCategory::VideoGeneration),
            Self::VideoFromPicture => (Making::VideoFromPicture, ModelCategory::ImageToVideo),
            Self::Speech => (Making::Speech, ModelCategory::Tts),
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
        "List the models image_gen (`makes: \"picture\"`), image_edit (`makes: \"picture_edit\"`), \
         video_gen and audio_gen can use now, from every service this server has a key for, \
         newest first. Use it when the user names a model, a maker or a service, or when the \
         usual model refuses. Give the ID it returns as `model`."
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
        let (making, category) = args.makes.listing();
        let registry = self.services.registry(making);
        let listing = list_models(&registry, Some(category), None, args.query.as_deref());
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

#[cfg(test)]
#[path = "../../tests/tools_media.rs"]
mod tests;
