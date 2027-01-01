//! `image_locate`: inspects a picture with a vision model and receives normalized `0..1000`
//! bounding boxes through a dedicated `report_regions` tool call.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, ContentPart, EDIT_BOX_SCALE, EditBox, LlmProvider, MAX_EDIT_BOXES, Message,
    Model, Provider, ReasoningLevel, SamplingParams, StreamEvent, ToolDefinition,
    tool::{Tool, ToolContext, ToolResult},
    validate_edit_boxes,
};
use futures::{StreamExt, future::join_all};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    crop::{self, ZoomCrop},
    input::{self, Picture},
    tools::Media,
};
use crate::{
    account::user::User,
    agent::{direct::DirectService, images, provider::Plan},
    app::{App, display_model_id, openrouter_model},
};

pub(crate) const LOCATE: &str = "image_locate";
const REPORT_REGIONS: &str = "report_regions";
const LOCATE_TIMEOUT_SECS: u64 = 120;
const LOCATE_MAX_TOKENS: u32 = 2048;
const MAX_TARGET_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 200;
const SCHEMA_MAX_PADDING_RECOMMENDED: u16 = 150;
const MAX_PADDING_RECOMMENDED: u16 = 250;

const SMALL_REGION_MAX_SPAN: u16 = 180;
const MIN_ZOOM_IMAGE_SIDE_PX: u32 = 800;
const MAX_ZOOM_PASSES: usize = 6;
const MIN_ZOOM_WINDOW_SPAN: u16 = 240;
const ZOOM_WINDOW_MULTIPLIER: u32 = 4;
const DEDUP_IOU_THRESHOLD: f64 = 0.65;

const MIN_RECOMMENDED_PAD: u16 = 6;
const MAX_EFFECTIVE_PAD: u16 = 35;
const SMALL_PAD_BOX_SPAN: u16 = 80;
const MIN_SMALL_BOX_PAD: u16 = 8;

const LOCATE_SYSTEM: &str = "You locate visual targets in pictures for an image editor. \
Inspect the picture and call the `report_regions` tool once. Do not answer in prose. \
Use normalized 0..1000 integer coordinates where (0, 0) is the top-left corner and \
(1000, 1000) is the bottom-right corner of the picture shown. Include every visible \
instance of the requested target. Each `ymin..ymax` and `xmin..xmax` box in `regions` \
must enclose the entire target completely without clipping any edge. Set \
`padding_recommended` (0..150) to the extra breathing room around the target needed \
for local inpainting so surrounding skin, lighting and texture blend cleanly. When the \
target is absent, call `report_regions` with `found: false` and `regions: []`.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisionFamily {
    ChatGpt,
    OpenRouter,
    Grok,
    Venice,
    Mistral,
    Zai,
    Xai,
}

impl VisionFamily {
    const ORDER: [Self; 7] = [
        Self::ChatGpt,
        Self::OpenRouter,
        Self::Grok,
        Self::Venice,
        Self::Mistral,
        Self::Zai,
        Self::Xai,
    ];

    fn of(model: &Model) -> Option<Self> {
        if let Some(service) = DirectService::of(model) {
            return Some(match service {
                DirectService::Venice => Self::Venice,
                DirectService::Mistral => Self::Mistral,
                DirectService::Zai => Self::Zai,
                DirectService::Xai => Self::Xai,
            });
        }

        match Plan::of(model) {
            Some(Plan::ChatGpt) => Some(Self::ChatGpt),
            Some(Plan::Grok) => Some(Self::Grok),
            None if model.provider == Provider::OpenRouter => Some(Self::OpenRouter),
            None => None,
        }
    }

    fn defaults(self) -> &'static [&'static str] {
        match self {
            Self::ChatGpt => &[
                "openai:gpt-6-luna",
                "openai:gpt-6.1-terra",
                "openai:gpt-6.2-sol",
            ],
            Self::OpenRouter => &[
                "openrouter:openai/gpt-6-luna",
                "openrouter:qwen/qwen4-35b-a3b",
                "openrouter:mistralai/mistral-5-flash",
            ],
            Self::Grok => &["grok:grok-4.3", "grok:grok-4.20", "grok:grok-4.7"],
            Self::Xai => &["xai:grok-4.3", "xai:grok-4.20", "xai:grok-4.7"],
            Self::Venice => &[
                "venice:qwen-4-35b-a3b",
                "venice:google-gemma-4-31b-it",
                "venice:z-ai-glm-5-3-flash",
            ],
            Self::Mistral => &[
                "mistral:mistral-5-flash",
                "mistral:mistral-5-nano",
                "mistral:mistral-small-3.2-24b-instruct",
            ],
            Self::Zai => &["zai:glm-5.3-flash", "zai:glm-4.6v", "zai:glm-5.4"],
        }
    }

    fn matches_catalog_id(self, id: &str) -> bool {
        match self {
            Self::ChatGpt => id.starts_with("openai:"),
            Self::Grok => id.starts_with("grok:"),
            Self::Venice => id.starts_with("venice:"),
            Self::Mistral => id.starts_with("mistral:"),
            Self::Zai => id.starts_with("zai:"),
            Self::Xai => id.starts_with("xai:"),
            Self::OpenRouter => !id.contains(':') && id.contains('/'),
        }
    }
}

/// Vision LLM access shared by `image_locate` calls in a turn.
#[derive(Clone)]
pub(crate) struct VisionContext {
    pub(crate) provider: Arc<dyn LlmProvider>,
    pub(crate) app: Option<Arc<App>>,
    pub(crate) vision_model: Option<Model>,
    pub(crate) turn_model: Option<Model>,
    pub(crate) fallback_models: Vec<Model>,
}

impl VisionContext {
    fn check_provider_runnable(&self, user: &User, candidate: &Model) -> Result<(), String> {
        let Some(app) = &self.app else {
            let matches_provider = candidate.provider == self.provider.provider()
                || candidate.provider == Provider::OpenRouter
                || self.vision_model.as_ref() == Some(candidate)
                || self.turn_model.as_ref() == Some(candidate)
                || self.fallback_models.contains(candidate);
            if matches_provider {
                return Ok(());
            }
            return Err(format!(
                "Provider \"{}\" is not configured on this server.",
                candidate.provider
            ));
        };

        if let Some(service) = DirectService::of(candidate) {
            if app.provider_supports(user.id(), candidate) {
                return Ok(());
            }
            let reason = if user.is_member() {
                service.not_shared()
            } else {
                service.not_connected()
            };
            return Err(reason.to_owned());
        }

        if let Some(plan) = Plan::of(candidate) {
            if app.provider_supports(user.id(), candidate) {
                return Ok(());
            }
            return Err(plan.not_connected().to_owned());
        }

        if candidate.provider == Provider::OpenRouter
            || candidate.provider == self.provider.provider()
        {
            if app.provider_supports(user.id(), candidate) {
                return Ok(());
            }
            let msg = if user.is_member() {
                "This server does not share OpenRouter. Pick a ChatGPT model."
            } else {
                "OpenRouter is not connected or enabled for chat. Connect or allow it in Settings > Models."
            };
            return Err(msg.to_owned());
        }

        Err(format!(
            "Provider \"{}\" is not configured for vision chat models here. Use an OpenRouter model ID (such as openai/gpt-6-luna) or a connected provider prefix (openrouter:, openai:, grok:, mistral:, venice:, zai:, xai:).",
            candidate.provider
        ))
    }

    async fn resolve_default_for_provider(&self, user: &User) -> Option<Model> {
        let app = self.app.as_ref()?;
        let mut families: Vec<VisionFamily> = Vec::with_capacity(VisionFamily::ORDER.len());

        if let Some(turn_family) = self.turn_model.as_ref().and_then(VisionFamily::of) {
            families.push(turn_family);
        }

        for family in VisionFamily::ORDER {
            if !families.contains(&family) {
                families.push(family);
            }
        }

        let listed = app.catalog.models(app, user.id(), false).await;

        for family in families {
            let family_listed = listed.as_ref().is_some_and(|models| {
                models
                    .iter()
                    .any(|info| family.matches_catalog_id(&info.id))
            });

            for raw in family.defaults() {
                let Ok(candidate) = openrouter_model(raw) else {
                    continue;
                };

                if self.check_provider_runnable(user, &candidate).is_err() {
                    break;
                }

                if family_listed {
                    let wanted = display_model_id(&candidate);
                    let in_catalog = listed.as_ref().is_some_and(|models| {
                        models.iter().any(|info| {
                            info.id == wanted
                                && info.capabilities.images
                                && info.capabilities.tool_calling
                        })
                    });

                    if in_catalog {
                        return Some(candidate);
                    }
                } else if self.provider.capabilities(&candidate).await.images {
                    return Some(candidate);
                }
            }
        }

        None
    }

    async fn resolve_model(&self, user: &User, requested: Option<&str>) -> Result<Model, String> {
        let requested = requested.map(str::trim).filter(|raw| !raw.is_empty());

        if let Some(raw) = requested {
            let candidate = if let Some(found) = self
                .app
                .as_ref()
                .and_then(|app| app.models.find(raw))
                .cloned()
                .or_else(|| {
                    self.fallback_models
                        .iter()
                        .find(|m| {
                            m.to_string() == raw || display_model_id(m) == raw || m.name() == raw
                        })
                        .cloned()
                }) {
                found
            } else if let Ok(parsed) = openrouter_model(raw) {
                parsed
            } else if raw.contains(':') {
                raw.parse::<Model>()
                    .map_err(|err| format!("Invalid model ID \"{raw}\": {err}"))?
            } else {
                return Err(format!(
                    "\"{raw}\" is not a valid vision model ID. Pass provider:model or an OpenRouter vendor/model ID such as openai/gpt-6-luna."
                ));
            };

            self.check_provider_runnable(user, &candidate)?;
            if !self.provider.capabilities(&candidate).await.images {
                return Err(format!(
                    "Model {} cannot inspect pictures (no vision support). Pick a vision-capable model.",
                    format_used_model(&candidate)
                ));
            }
            return Ok(candidate);
        }

        if let Some(vision) = &self.vision_model
            && self.check_provider_runnable(user, vision).is_ok()
            && self.provider.capabilities(vision).await.images
        {
            return Ok(vision.clone());
        }

        if let Some(cheap_default) = self.resolve_default_for_provider(user).await {
            return Ok(cheap_default);
        }

        let mut candidates: Vec<Model> = Vec::new();
        if let Some(turn) = &self.turn_model
            && !candidates.contains(turn)
        {
            candidates.push(turn.clone());
        }
        for model in &self.fallback_models {
            if !candidates.contains(model) {
                candidates.push(model.clone());
            }
        }
        if let Some(app) = &self.app
            && let Some(plan_default) = app.plan_default_model(user.id())
            && !candidates.contains(&plan_default)
        {
            candidates.push(plan_default);
        }

        for candidate in candidates {
            if self.check_provider_runnable(user, &candidate).is_ok()
                && self.provider.capabilities(&candidate).await.images
            {
                return Ok(candidate);
            }
        }

        if let Some(app) = &self.app
            && let Some(listed) = app.catalog.models(app, user.id(), false).await
        {
            for info in listed.iter() {
                if info.capabilities.images
                    && info.capabilities.tool_calling
                    && let Ok(candidate) = openrouter_model(&info.id)
                    && self.check_provider_runnable(user, &candidate).is_ok()
                {
                    return Ok(candidate);
                }
            }
        }

        Err("No vision-capable model is available for this account. Pass a vision model ID in `model` or connect one in Settings > Models.".to_owned())
    }
}

fn format_used_model(model: &Model) -> String {
    match &model.provider {
        Provider::OpenRouter => model.name().to_owned(),
        _ => {
            let shown = display_model_id(model);
            if shown.contains(':') {
                shown
            } else {
                model.to_string()
            }
        }
    }
}

fn report_regions_tool() -> ToolDefinition {
    ToolDefinition {
        name: REPORT_REGIONS.to_owned(),
        description: "Report every bounding box matching the target in normalized 0..1000 image coordinates (0 = top/left edge, 1000 = bottom/right edge), or found: false with an empty regions list when the target is absent.".to_owned(),
        deferred: false,
        namespace: None,
        parameters: json!({
            "type": "object",
            "properties": {
                "found": {
                    "type": "boolean",
                    "description": "True when at least one matching target region is visible in the picture, false when absent"
                },
                "regions": {
                    "type": "array",
                    "maxItems": MAX_EDIT_BOXES,
                    "description": "Every matching target region in normalized 0..1000 coordinates, enclosing the entire target without clipping edges",
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": {
                                "type": "string",
                                "minLength": 1,
                                "maxLength": MAX_LABEL_CHARS,
                                "description": "Short label for this matched instance"
                            },
                            "ymin": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": EDIT_BOX_SCALE
                            },
                            "xmin": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": EDIT_BOX_SCALE
                            },
                            "ymax": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": EDIT_BOX_SCALE
                            },
                            "xmax": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": EDIT_BOX_SCALE
                            },
                            "padding_recommended": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": SCHEMA_MAX_PADDING_RECOMMENDED,
                                "description": "Optional extra normalized padding (0..150) around this target for local inpainting"
                            }
                        },
                        "required": ["label", "ymin", "xmin", "ymax", "xmax"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["found", "regions"],
            "additionalProperties": false
        }),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocateArgs {
    image: Picture,
    target: String,
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportedRegions {
    found: bool,
    regions: Vec<ReportedRegion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportedRegion {
    label: String,
    ymin: u16,
    xmin: u16,
    ymax: u16,
    xmax: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    padding_recommended: Option<u16>,
}

pub(super) struct ImageLocateTool {
    pub(super) media: Arc<Media>,
}

#[async_trait]
impl Tool for ImageLocateTool {
    fn name(&self) -> &str {
        LOCATE
    }

    fn description(&self) -> &str {
        "Inspect a picture with a vision model to locate every visible instance of `target` \
         (for example \"tattoo on wrist\", \"red wooden sign\", or \"person in background\"). \
         Returns `found`, `image`, `file_id`, `regions` and padded normalized `0..1000` \
         `edit_boxes` that can be passed directly into `image_edit`. Safe to call concurrently \
         across multiple pictures."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "image": input::schema("The picture to inspect"),
                "target": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_TARGET_CHARS,
                    "description": "What to locate in the picture, such as \"tattoo on wrist\" or \"wooden street sign\""
                },
                "model": {
                    "type": "string",
                    "description": "Optional vision-capable chat model ID (such as \"openai/gpt-6-luna\", \"openai:gpt-6-luna\", \"venice:qwen-4-35b-a3b\", or \"grok:grok-4.3\"). Omit to pick a fast, cheap vision model for the connected provider automatically."
                }
            },
            "required": ["image", "target"],
            "additionalProperties": false
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(LOCATE_TIMEOUT_SECS)
    }

    fn concurrent(&self) -> bool {
        true
    }

    fn humanize(&self, args: &Value) -> String {
        match args
            .get("target")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(target) => format!("Locating {target}…"),
            None => "Inspecting picture…".into(),
        }
    }

    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let id = ctx.tool_call_id;
        let args: LocateArgs = match ctx.parse_args(LOCATE) {
            Ok(args) => args,
            Err(error) => return Ok(ToolResult::failure(id, error.to_string())),
        };

        let target = args.target.trim();
        if target.is_empty() {
            return Ok(ToolResult::failure(id, "target cannot be empty."));
        }
        if target.chars().count() > MAX_TARGET_CHARS {
            return Ok(ToolResult::failure(
                id,
                format!("target may be at most {MAX_TARGET_CHARS} characters."),
            ));
        }

        let Some(vision) = &self.media.vision else {
            return Ok(ToolResult::failure(
                id,
                "No vision model is configured on this server.",
            ));
        };

        let model = match vision
            .resolve_model(&self.media.user, args.model.as_deref())
            .await
        {
            Ok(model) => model,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };
        let used_model = format_used_model(&model);
        let reasoning = if vision.provider.capabilities(&model).await.reasoning {
            ReasoningLevel::Low
        } else {
            ReasoningLevel::Off
        };

        let loaded = match input::load(
            &self.media.user,
            self.media.chat,
            &self.media.sent,
            &args.image,
        )
        .await
        {
            Ok(loaded) => loaded,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let mut parts = images::previews(std::slice::from_ref(&loaded.url)).await;
        let image_part = match parts.pop() {
            Some(part) => part,
            None => {
                let fallback_url = loaded.url.clone();
                let fallback =
                    tokio::task::spawn_blocking(move || crop::preview_part(&fallback_url))
                        .await
                        .ok()
                        .flatten();
                let Some(part) = fallback else {
                    return Ok(ToolResult::failure(
                        id,
                        "Could not decode the picture for inspection.",
                    ));
                };
                part
            }
        };

        let pass1_prompt =
            format!("Locate every instance of this target and call `{REPORT_REGIONS}`: {target}");
        let pass1_future = request_reported_regions(
            vision,
            &model,
            &used_model,
            self.media.user.id(),
            reasoning,
            pass1_prompt,
            image_part,
        );
        let Some(pass1_result) = ctx.cancel_token().run_until_cancelled(pass1_future).await else {
            return Ok(ToolResult::failure(id, "Cancelled."));
        };

        let reported = match pass1_result {
            Ok(parsed) => parsed,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let resolved_file_id = match &loaded.source {
            Picture::FileId(fid) => Some(fid.as_str()),
            Picture::Attached(_) => None,
        };

        if !reported.found || reported.regions.is_empty() {
            let out = json!({
                "found": false,
                "image": loaded.source,
                "file_id": resolved_file_id,
                "edit_boxes": [],
                "regions": [],
                "model": used_model,
            });
            return Ok(ToolResult::success(id, out.to_string()));
        }

        if reported.regions.len() > MAX_EDIT_BOXES {
            return Ok(ToolResult::failure(
                id,
                format!(
                    "Vision model {used_model} returned {} regions (at most {MAX_EDIT_BOXES} allowed).",
                    reported.regions.len()
                ),
            ));
        }

        let mut pass1_regions = Vec::with_capacity(reported.regions.len());
        let mut raw_boxes = Vec::with_capacity(reported.regions.len());

        for mut region in reported.regions {
            let label = region.label.trim().to_owned();
            if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "Vision model {used_model} returned an empty or overly long region label."
                    ),
                ));
            }
            if let Some(pad) = region.padding_recommended {
                if pad > MAX_PADDING_RECOMMENDED {
                    return Ok(ToolResult::failure(
                        id,
                        format!(
                            "Vision model {used_model} returned padding_recommended > {MAX_PADDING_RECOMMENDED}."
                        ),
                    ));
                }
                region.padding_recommended = Some(pad.min(SCHEMA_MAX_PADDING_RECOMMENDED));
            }

            region.label = label;
            raw_boxes.push(EditBox {
                ymin: region.ymin,
                xmin: region.xmin,
                ymax: region.ymax,
                xmax: region.xmax,
            });
            pass1_regions.push(region);
        }

        if let Err(reason) = validate_edit_boxes(&raw_boxes) {
            return Ok(ToolResult::failure(
                id,
                format!("Vision model {used_model} returned invalid box coordinates: {reason}"),
            ));
        }

        let zoom_windows = select_zoom_windows(&pass1_regions);
        let mut replacements: BTreeMap<usize, Vec<ReportedRegion>> = BTreeMap::new();

        if !zoom_windows.is_empty() {
            let zoom_url = loaded.url.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                crop::prepare_zoom_crops(&zoom_url, &zoom_windows, MIN_ZOOM_IMAGE_SIDE_PX)
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();

            if ctx.cancel_token().is_cancelled() {
                return Ok(ToolResult::failure(id, "Cancelled."));
            }

            if !prepared.is_empty() {
                let user_id = self.media.user.id();
                let refining = join_all(prepared.into_iter().map(|(index, zoom_crop)| {
                    let model = &model;
                    let used_model = &used_model;
                    let pass1_region = &pass1_regions[index];
                    async move {
                        let prompt = format!(
                            "This is a zoomed-in crop of a larger picture. Locate every visible \
                             instance of this target inside this crop and call `{REPORT_REGIONS}` \
                             with 0..1000 coordinates relative to this crop's edges: {target}"
                        );
                        let res = request_reported_regions(
                            vision,
                            model,
                            used_model,
                            user_id,
                            reasoning,
                            prompt,
                            zoom_crop.part.clone(),
                        )
                        .await;
                        match res {
                            Ok(sub_reported) => {
                                map_zoom_regions(pass1_region, &zoom_crop, sub_reported)
                                    .map(|mapped| (index, mapped))
                            }
                            Err(error) => {
                                log::debug!(
                                    "image_locate zoom pass fell back to pass 1 for region {index}: {error}"
                                );
                                None
                            }
                        }
                    }
                }));

                let Some(refined_results) = ctx.cancel_token().run_until_cancelled(refining).await
                else {
                    return Ok(ToolResult::failure(id, "Cancelled."));
                };

                for (index, mapped) in refined_results.into_iter().flatten() {
                    replacements.insert(index, mapped);
                }
            }
        }

        let cleaned_regions = merge_and_dedup_regions(pass1_regions, replacements);
        let edit_boxes: Vec<EditBox> = cleaned_regions.iter().map(padded_edit_box).collect();

        if let Err(reason) = validate_edit_boxes(&edit_boxes) {
            return Ok(ToolResult::failure(
                id,
                format!("Vision model {used_model} returned invalid box coordinates: {reason}"),
            ));
        }

        let out = json!({
            "found": true,
            "image": loaded.source,
            "file_id": resolved_file_id,
            "edit_boxes": edit_boxes,
            "regions": cleaned_regions,
            "model": used_model,
        });
        Ok(ToolResult::success(id, out.to_string()))
    }
}

async fn request_reported_regions(
    vision: &VisionContext,
    model: &Model,
    used_model: &str,
    user_id: &str,
    reasoning: ReasoningLevel,
    prompt: String,
    image_part: ContentPart,
) -> Result<ReportedRegions, String> {
    let request = CompletionRequest {
        model: model.clone(),
        messages: vec![
            Message::system(LOCATE_SYSTEM),
            Message::user_with_parts(prompt, vec![image_part]),
        ],
        tools: vec![report_regions_tool()],
        max_tokens: Some(LOCATE_MAX_TOKENS),
        reasoning,
        reasoning_summary: None,
        sampling: SamplingParams::default(),
        modalities: Vec::new(),
        audio_config: None,
        image_config: None,
        user: Some(user_id.to_owned()),
        provider_preferences: vision.app.as_ref().and_then(|app| app.routing_for(model)),
        session_id: None,
    };

    let mut stream = vision.provider.complete(request);
    let mut calls: BTreeMap<usize, (String, String)> = BTreeMap::new();

    while let Some(event) = stream.next().await {
        match event {
            Ok(StreamEvent::ToolCallStart { index, name, .. }) => {
                calls.insert(index, (name, String::new()));
            }
            Ok(StreamEvent::ToolCallDelta { index, arguments }) => {
                if let Some((_, buf)) = calls.get_mut(&index) {
                    buf.push_str(&arguments);
                }
            }
            Ok(StreamEvent::Finished(_)) => break,
            Ok(_) => {}
            Err(error) => {
                return Err(format!("Vision model {used_model} failed: {error:#}"));
            }
        }
    }

    let Some((_, raw_args)) = calls.values().find(|(name, _)| name == REPORT_REGIONS) else {
        return Err(format!(
            "Vision model {used_model} did not call {REPORT_REGIONS}."
        ));
    };

    serde_json::from_str(raw_args).map_err(|error| {
        format!("Vision model {used_model} returned invalid {REPORT_REGIONS} arguments: {error}")
    })
}

fn select_zoom_windows(regions: &[ReportedRegion]) -> Vec<(usize, EditBox)> {
    let mut candidates: Vec<(u32, usize)> = regions
        .iter()
        .enumerate()
        .filter_map(|(index, region)| {
            let w = region.xmax - region.xmin;
            let h = region.ymax - region.ymin;
            (w <= SMALL_REGION_MAX_SPAN && h <= SMALL_REGION_MAX_SPAN)
                .then_some((u32::from(w) * u32::from(h), index))
        })
        .collect();

    candidates.sort_unstable();
    candidates.truncate(MAX_ZOOM_PASSES);

    let mut windows: Vec<(usize, EditBox)> = candidates
        .into_iter()
        .map(|(_, index)| (index, zoom_window_for(&regions[index])))
        .collect();
    windows.sort_unstable_by_key(|&(index, _)| index);
    windows
}

fn zoom_window_1d(min: u16, max: u16, span: u16) -> (u16, u16) {
    let span = span.clamp(1, EDIT_BOX_SCALE);
    let center_twice = u32::from(min) + u32::from(max);
    let span_u32 = u32::from(span);
    let start = if center_twice <= span_u32 {
        0
    } else {
        ((center_twice - span_u32) / 2).min(u32::from(EDIT_BOX_SCALE - span)) as u16
    };
    (start, start + span)
}

fn zoom_window_for(region: &ReportedRegion) -> EditBox {
    let box_span = (region.xmax - region.xmin).max(region.ymax - region.ymin);
    let win_span = (u32::from(box_span) * ZOOM_WINDOW_MULTIPLIER)
        .clamp(u32::from(MIN_ZOOM_WINDOW_SPAN), u32::from(EDIT_BOX_SCALE))
        as u16;
    let (ymin, ymax) = zoom_window_1d(region.ymin, region.ymax, win_span);
    let (xmin, xmax) = zoom_window_1d(region.xmin, region.xmax, win_span);
    EditBox {
        ymin,
        xmin,
        ymax,
        xmax,
    }
}

fn map_crop_coord(coord: u16, px_offset: u32, px_span: u32, full_span: u32) -> u16 {
    let scale = u64::from(EDIT_BOX_SCALE);
    let numer = scale * u64::from(px_offset) + u64::from(coord) * u64::from(px_span);
    let denom = u64::from(full_span.max(1));
    ((numer + denom / 2) / denom).min(scale) as u16
}

fn ensure_non_empty_span(min: u16, max: u16) -> (u16, u16) {
    let min = min.min(EDIT_BOX_SCALE);
    let max = max.min(EDIT_BOX_SCALE);
    if min < max {
        (min, max)
    } else if min < EDIT_BOX_SCALE {
        (min, min + 1)
    } else {
        (EDIT_BOX_SCALE - 1, EDIT_BOX_SCALE)
    }
}

fn map_zoom_regions(
    pass1_region: &ReportedRegion,
    crop: &ZoomCrop,
    reported: ReportedRegions,
) -> Option<Vec<ReportedRegion>> {
    if !reported.found || reported.regions.is_empty() {
        return None;
    }

    let scale = u64::from(EDIT_BOX_SCALE);
    let win_w = ((u64::from(crop.rect.width) * scale + u64::from(crop.full_width) / 2)
        / u64::from(crop.full_width.max(1))) as u16;
    let win_h = ((u64::from(crop.rect.height) * scale + u64::from(crop.full_height) / 2)
        / u64::from(crop.full_height.max(1))) as u16;
    let win_span = win_w.max(win_h).clamp(1, EDIT_BOX_SCALE);

    let mut mapped = Vec::new();
    for sub in reported.regions.into_iter().take(MAX_EDIT_BOXES) {
        if sub.ymin >= sub.ymax
            || sub.xmin >= sub.xmax
            || sub.ymax > EDIT_BOX_SCALE
            || sub.xmax > EDIT_BOX_SCALE
        {
            continue;
        }

        let raw_ymin = map_crop_coord(sub.ymin, crop.rect.y, crop.rect.height, crop.full_height);
        let raw_ymax = map_crop_coord(sub.ymax, crop.rect.y, crop.rect.height, crop.full_height);
        let (ymin, ymax) = ensure_non_empty_span(raw_ymin, raw_ymax);

        let raw_xmin = map_crop_coord(sub.xmin, crop.rect.x, crop.rect.width, crop.full_width);
        let raw_xmax = map_crop_coord(sub.xmax, crop.rect.x, crop.rect.width, crop.full_width);
        let (xmin, xmax) = ensure_non_empty_span(raw_xmin, raw_xmax);

        let trimmed = sub.label.trim();
        let label = if trimmed.is_empty() {
            pass1_region.label.clone()
        } else if trimmed.chars().count() > MAX_LABEL_CHARS {
            trimmed.chars().take(MAX_LABEL_CHARS).collect()
        } else {
            trimmed.to_owned()
        };

        let padding_recommended = match sub.padding_recommended {
            Some(0) => Some(0),
            Some(pad) => {
                let clamped = pad.min(MAX_PADDING_RECOMMENDED);
                let scaled = ((u32::from(clamped) * u32::from(win_span) + 500)
                    / u32::from(EDIT_BOX_SCALE))
                .clamp(1, u32::from(SCHEMA_MAX_PADDING_RECOMMENDED))
                    as u16;
                Some(scaled)
            }
            None => pass1_region.padding_recommended,
        };

        mapped.push(ReportedRegion {
            label,
            ymin,
            xmin,
            ymax,
            xmax,
            padding_recommended,
        });
    }

    (!mapped.is_empty()).then_some(mapped)
}

fn region_iou(a: &ReportedRegion, b: &ReportedRegion) -> f64 {
    let ix0 = a.xmin.max(b.xmin);
    let iy0 = a.ymin.max(b.ymin);
    let ix1 = a.xmax.min(b.xmax);
    let iy1 = a.ymax.min(b.ymax);
    if ix0 >= ix1 || iy0 >= iy1 {
        return 0.0;
    }

    let inter = f64::from(u32::from(ix1 - ix0) * u32::from(iy1 - iy0));
    let area_a = f64::from(u32::from(a.xmax - a.xmin) * u32::from(a.ymax - a.ymin));
    let area_b = f64::from(u32::from(b.xmax - b.xmin) * u32::from(b.ymax - b.ymin));
    let union = area_a + area_b - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

fn merge_and_dedup_regions(
    pass1_regions: Vec<ReportedRegion>,
    mut replacements: BTreeMap<usize, Vec<ReportedRegion>>,
) -> Vec<ReportedRegion> {
    let mut kept: Vec<(ReportedRegion, bool)> = Vec::with_capacity(pass1_regions.len());

    let mut push_deduped = |candidate: ReportedRegion, is_refined: bool| {
        if let Some((existing, existing_refined)) = kept
            .iter_mut()
            .find(|(existing, _)| region_iou(existing, &candidate) > DEDUP_IOU_THRESHOLD)
        {
            if !*existing_refined && is_refined {
                *existing = candidate;
                *existing_refined = true;
            }
            return;
        }
        kept.push((candidate, is_refined));
    };

    for (index, pass1) in pass1_regions.into_iter().enumerate() {
        match replacements.remove(&index) {
            Some(refined_list) => {
                for refined in refined_list {
                    push_deduped(refined, true);
                }
            }
            None => push_deduped(pass1, false),
        }
    }

    kept.truncate(MAX_EDIT_BOXES);
    kept.into_iter().map(|(region, _)| region).collect()
}

fn effective_edit_box_padding(region: &ReportedRegion) -> u16 {
    let base = match region.padding_recommended {
        Some(0) | None => 0,
        Some(pad) => pad.clamp(MIN_RECOMMENDED_PAD, MAX_EFFECTIVE_PAD),
    };
    let span = (region.xmax - region.xmin).max(region.ymax - region.ymin);
    if span <= SMALL_PAD_BOX_SPAN && base < MIN_SMALL_BOX_PAD {
        MIN_SMALL_BOX_PAD
    } else {
        base
    }
}

fn padded_edit_box(region: &ReportedRegion) -> EditBox {
    let pad = effective_edit_box_padding(region);
    EditBox {
        ymin: region.ymin.saturating_sub(pad),
        xmin: region.xmin.saturating_sub(pad),
        ymax: region.ymax.saturating_add(pad).min(EDIT_BOX_SCALE),
        xmax: region.xmax.saturating_add(pad).min(EDIT_BOX_SCALE),
    }
}
