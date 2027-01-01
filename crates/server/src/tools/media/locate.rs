//! `image_locate`: inspects a picture with a vision model and receives normalized `0..1000`
//! bounding boxes through a dedicated `report_regions` tool call.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use flashmind::types::{
    CompletionRequest, EDIT_BOX_SCALE, EditBox, LlmProvider, MAX_EDIT_BOXES, Message, Model,
    Provider, ReasoningLevel, SamplingParams, StreamEvent, ToolDefinition,
    tool::{Tool, ToolContext, ToolResult},
    validate_edit_boxes,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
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
const LOCATE_MAX_TOKENS: u32 = 1024;
const MAX_TARGET_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 200;
const MAX_PADDING_RECOMMENDED: u16 = 250;

const LOCATE_SYSTEM: &str = "You locate visual targets in pictures for an image editor. \
Inspect the picture and call the `report_regions` tool once. Do not answer in prose. \
Use normalized 0..1000 integer coordinates where (0, 0) is the top-left corner and \
(1000, 1000) is the bottom-right corner of the picture. Include every visible instance \
of the requested target with tight-yet-complete boxes padded slightly by about 15 to 25 \
units around object edges so surrounding skin, lighting and texture blend cleanly when \
edited. When the target is absent, call `report_regions` with `found: false` and `regions: []`.";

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
                    "description": "Every matching target region in normalized 0..1000 coordinates, padded slightly (~15-25 units) around object edges",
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
                                "maximum": MAX_PADDING_RECOMMENDED,
                                "description": "Optional extra normalized padding (0..250) recommended around this region"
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
         Returns `found`, `image`, `file_id`, `regions` and normalized `0..1000` `edit_boxes` \
         that can be passed directly into `image_edit`. Safe to call concurrently across \
         multiple pictures."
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
        let Some(image_part) = parts.pop() else {
            return Ok(ToolResult::failure(
                id,
                "Could not decode the picture for inspection.",
            ));
        };

        let request = CompletionRequest {
            model: model.clone(),
            messages: vec![
                Message::system(LOCATE_SYSTEM),
                Message::user_with_parts(
                    format!(
                        "Locate every instance of this target and call `{REPORT_REGIONS}`: {target}"
                    ),
                    vec![image_part],
                ),
            ],
            tools: vec![report_regions_tool()],
            max_tokens: Some(LOCATE_MAX_TOKENS),
            reasoning: ReasoningLevel::Off,
            reasoning_summary: None,
            sampling: SamplingParams::default(),
            modalities: Vec::new(),
            audio_config: None,
            image_config: None,
            user: Some(self.media.user.id().to_owned()),
            provider_preferences: vision.app.as_ref().and_then(|app| app.routing_for(&model)),
            session_id: None,
        };

        let collecting = async {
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
                        return Err::<BTreeMap<usize, (String, String)>, String>(format!(
                            "Vision model {used_model} failed: {error:#}"
                        ));
                    }
                }
            }

            Ok(calls)
        };

        let Some(collected) = ctx.cancel_token().run_until_cancelled(collecting).await else {
            return Ok(ToolResult::failure(id, "Cancelled."));
        };

        let calls = match collected {
            Ok(calls) => calls,
            Err(reason) => return Ok(ToolResult::failure(id, reason)),
        };

        let Some((_, raw_args)) = calls.values().find(|(name, _)| name == REPORT_REGIONS) else {
            return Ok(ToolResult::failure(
                id,
                format!("Vision model {used_model} did not call {REPORT_REGIONS}."),
            ));
        };

        let reported: ReportedRegions = match serde_json::from_str(raw_args) {
            Ok(parsed) => parsed,
            Err(error) => {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "Vision model {used_model} returned invalid {REPORT_REGIONS} arguments: {error}"
                    ),
                ));
            }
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

        let mut cleaned_regions = Vec::with_capacity(reported.regions.len());
        let mut edit_boxes = Vec::with_capacity(reported.regions.len());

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
            if region
                .padding_recommended
                .is_some_and(|pad| pad > MAX_PADDING_RECOMMENDED)
            {
                return Ok(ToolResult::failure(
                    id,
                    format!(
                        "Vision model {used_model} returned padding_recommended > {MAX_PADDING_RECOMMENDED}."
                    ),
                ));
            }

            region.label = label;
            edit_boxes.push(EditBox {
                ymin: region.ymin,
                xmin: region.xmin,
                ymax: region.ymax,
                xmax: region.xmax,
            });
            cleaned_regions.push(region);
        }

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
