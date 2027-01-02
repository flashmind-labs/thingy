//! Image providers for Google AI and OpenAI that capture `usageMetadata` / `usage`
//! token counts and compute USD costs instead of dropping provider usage blocks.

use std::time::Duration;

use crate::agent::images::run_image_work;
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    llm::{
        OpenAiProvider,
        image_edit::{ImageEditBackend, ImageEditProvider},
    },
    types::{
        CompletionRequest, CompletionStream, FinishReason, ImageEditOptions, ImageEditRequest,
        ImageGenRequest, ImageOutputFormat, LlmProvider, Model, ModelCapabilities, ModelInfo,
        Provider, StreamEvent, SttRequest, TokenUsage, TtsRequest, VideoGenRequest, Voice,
        stitch_edit_boxes, validate_edit_boxes,
    },
};
use futures::StreamExt;
use reqwest::Client;
use rust_decimal::Decimal;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use url::Url;

const IMAGE_HTTP_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// Google Gemini media provider that preserves `usageMetadata` token counts and estimates USD cost
/// on `:generateContent` image requests while delegating model listing and video generation.
pub(super) struct GoogleMediaProvider {
    inner: ImageEditProvider,
    client: Client,
    base_url: Url,
    key: SecretString,
}

impl GoogleMediaProvider {
    pub(super) fn new(key: impl Into<SecretString>, base_url: Option<Url>) -> Result<Self> {
        let key = key.into();
        let inner = ImageEditProvider::new(
            ImageEditBackend::Google,
            key.expose_secret().to_owned(),
            base_url.clone(),
            Map::new(),
        )?;
        let base_url = match base_url {
            Some(url) => url,
            None => Url::parse("https://generativelanguage.googleapis.com/")?,
        };
        let client = Client::builder()
            .timeout(IMAGE_HTTP_TIMEOUT)
            .read_timeout(IMAGE_HTTP_TIMEOUT)
            .build()?;
        Ok(Self {
            inner,
            client,
            base_url,
            key,
        })
    }

    fn run_image(&self, mut request: ImageEditRequest) -> CompletionStream {
        let edit_boxes = std::mem::take(&mut request.edit_boxes);
        let base_image = request.images.first().cloned();
        let output_format = request.output_format;
        let client = self.client.clone();
        let base_url = self.base_url.clone();
        let key = self.key.clone();

        Box::pin(async_stream::try_stream! {
            if !edit_boxes.is_empty() {
                validate_edit_boxes(&edit_boxes).map_err(anyhow::Error::msg)?;
                if base_image.is_none() {
                    Err(anyhow::anyhow!("edit_boxes requires at least one input image"))?;
                }
            }

            let (mut mime, mut data, usage) =
                google_generate_image(&client, &base_url, &key, request).await?;

            if !edit_boxes.is_empty()
                && let Some(base_url) = base_image
            {
                let base = load_picture_bytes(&client, &base_url).await?;
                let (stitched, stitched_mime) = run_image_work(move || {
                    stitch_edit_boxes(&base.1, &data, &edit_boxes, output_format)
                })
                .await
                .context("edit_boxes stitch task failed")??;
                data = stitched;
                mime = stitched_mime.to_owned();
            }

            yield StreamEvent::FileAttachment {
                filename: String::new(),
                media_type: mime,
                data,
            };
            if let Some(usage) = usage {
                yield StreamEvent::Usage(usage);
            }
            yield StreamEvent::Finished(FinishReason::Stop);
        })
    }
}

#[async_trait]
impl LlmProvider for GoogleMediaProvider {
    fn name(&self) -> &str {
        "google"
    }

    fn provider(&self) -> Provider {
        Provider::Custom("google".into())
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.inner.complete(request)
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn generate_image(&self, request: ImageGenRequest) -> CompletionStream {
        match google_generation_to_edit(request) {
            Ok(edit) => self.run_image(edit),
            Err(error) => Box::pin(futures::stream::once(async { Err(error) })),
        }
    }

    fn edit_image(&self, request: ImageEditRequest) -> CompletionStream {
        if request.images.is_empty() {
            return Box::pin(futures::stream::once(async {
                Err(anyhow::anyhow!("at least one input image is required"))
            }));
        }
        self.run_image(request)
    }

    fn generate_video(&self, request: VideoGenRequest) -> CompletionStream {
        self.inner.generate_video(request)
    }
}

fn google_generation_to_edit(request: ImageGenRequest) -> Result<ImageEditRequest> {
    ensure!(
        request.n.is_none_or(|n| n == 1),
        "Google makes one image per request"
    );
    ensure!(
        request.style.is_none(),
        "Google image generation does not support --style"
    );
    ensure!(
        !request
            .size
            .as_deref()
            .is_some_and(|size| size.contains(['x', 'X'])),
        "Google image sizes are tiers such as 1K or 2K; use --aspect-ratio for the shape"
    );
    Ok(ImageEditRequest {
        model: request.model,
        prompt: request.prompt,
        images: request.input_references,
        resolution: request.size.map(|size| size.to_uppercase()),
        aspect_ratio: request.aspect_ratio,
        quality: request.quality,
        mask: None,
        output_format: request.output_format,
        edit_boxes: Vec::new(),
    })
}

async fn google_generate_image(
    client: &Client,
    base: &Url,
    key: &SecretString,
    request: ImageEditRequest,
) -> Result<(String, Vec<u8>, Option<TokenUsage>)> {
    ensure!(
        request.mask.is_none(),
        "Google images do not support --mask"
    );
    ensure!(
        request.output_format.is_none(),
        "Google images do not support --format"
    );
    ensure!(
        request.quality.is_none(),
        "Google images do not support --quality"
    );
    ensure!(
        !request.model.contains('/'),
        "Google model must be a model ID"
    );

    let mut parts = vec![json!({ "text": request.prompt })];
    for image in &request.images {
        let (mime, bytes) = load_picture_bytes(client, image).await?;
        parts.push(json!({
            "inlineData": {
                "mimeType": mime,
                "data": STANDARD.encode(bytes),
            }
        }));
    }

    let mut image_config = Map::new();
    if let Some(size) = request.resolution {
        image_config.insert("imageSize".into(), json!(size));
    }
    if let Some(ratio) = request.aspect_ratio {
        image_config.insert("aspectRatio".into(), json!(ratio));
    }
    let mut config = json!({ "responseModalities": ["IMAGE"] });
    if !image_config.is_empty() {
        config["imageConfig"] = Value::Object(image_config);
    }

    let body = json!({
        "contents": [{ "parts": parts }],
        "generationConfig": config,
    });
    let url = join_segments(
        base,
        &[
            "v1beta",
            "models",
            &format!("{}:generateContent", request.model),
        ],
    )?;
    let response = client
        .post(url)
        .header("x-goog-api-key", key.expose_secret())
        .json(&body)
        .send()
        .await
        .context("Google image request failed")?;
    let payload = read_json(response).await?;
    let usage = parse_google_usage(&request.model, &payload);

    if let Some(parts) = payload
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
    {
        let mut text_notes = Vec::new();
        for part in parts {
            if let Some(data) = part.get("inlineData").or_else(|| part.get("inline_data")) {
                let mime = data
                    .get("mimeType")
                    .or_else(|| data.get("mime_type"))
                    .and_then(Value::as_str)
                    .context("Google image has no MIME type")?;
                let encoded = data
                    .get("data")
                    .and_then(Value::as_str)
                    .context("Google image has no data")?;
                let bytes = STANDARD
                    .decode(encoded.trim())
                    .context("Google image base64 is invalid")?;
                return Ok((mime.to_owned(), bytes, usage));
            }
            if let Some(text) = part
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                text_notes.push(text);
            }
        }
        if !text_notes.is_empty() {
            bail!(
                "Google returned text instead of an image: {}",
                text_notes.join(" ")
            );
        }
    }

    if let Some(reason) = payload
        .pointer("/promptFeedback/blockReason")
        .or_else(|| payload.pointer("/candidates/0/finishReason"))
        .and_then(Value::as_str)
        .filter(|r| !r.eq_ignore_ascii_case("STOP"))
    {
        bail!("Google blocked or refused the image ({reason})");
    }

    bail!("Google returned no image")
}

fn parse_google_usage(model: &str, payload: &Value) -> Option<TokenUsage> {
    let meta = payload.get("usageMetadata")?;
    let prompt_tokens = meta
        .get("promptTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let candidates_tokens = meta
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let thoughts_tokens = meta
        .get("thoughtsTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let completion_tokens = candidates_tokens.saturating_add(thoughts_tokens);
    let total_tokens = meta
        .get("totalTokenCount")
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .filter(|&n| n > 0)
        .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));

    if prompt_tokens == 0 && completion_tokens == 0 && total_tokens == 0 {
        return None;
    }

    let image_output_tokens = meta
        .get("candidatesTokensDetails")
        .and_then(Value::as_array)
        .and_then(|details| {
            let mut sum = 0u32;
            let mut found = false;
            for item in details {
                if item
                    .get("modality")
                    .and_then(Value::as_str)
                    .is_some_and(|m| m.eq_ignore_ascii_case("IMAGE"))
                    && let Some(count) = item.get("tokenCount").and_then(Value::as_u64)
                {
                    sum = sum.saturating_add(count as u32);
                    found = true;
                }
            }
            found.then_some(sum)
        })
        .unwrap_or(candidates_tokens);
    let text_output_tokens = candidates_tokens
        .saturating_sub(image_output_tokens)
        .saturating_add(thoughts_tokens);

    Some(TokenUsage {
        billed_usd: estimate_google_image_usd(
            model,
            prompt_tokens,
            text_output_tokens,
            image_output_tokens,
        ),
        response_model: Some(model.to_owned()),
        provider: Some("google".into()),
        prompt_tokens,
        completion_tokens,
        total_tokens,
        reasoning_tokens: thoughts_tokens,
        ..TokenUsage::default()
    })
}

/// Published per-million-token USD rates `(prompt_per_m, text_out_per_m, image_out_per_m)` for Gemini image models.
pub(super) fn estimate_google_image_usd(
    model: &str,
    prompt_tokens: u32,
    text_output_tokens: u32,
    image_output_tokens: u32,
) -> Option<Decimal> {
    let lower = model.to_ascii_lowercase();
    let (prompt_per_m, text_per_m, image_per_m) = if lower.contains("3-pro-image") {
        (
            Decimal::new(200, 2),
            Decimal::new(1200, 2),
            Decimal::new(12000, 2),
        )
    } else if lower.contains("3.1-flash-lite-image") {
        (
            Decimal::new(25, 2),
            Decimal::new(150, 2),
            Decimal::new(3000, 2),
        )
    } else if lower.contains("3.1-flash-image") {
        (
            Decimal::new(50, 2),
            Decimal::new(300, 2),
            Decimal::new(6000, 2),
        )
    } else if lower.contains("2.5-flash-image") {
        (
            Decimal::new(30, 2),
            Decimal::new(250, 2),
            Decimal::new(3000, 2),
        )
    } else if lower.contains("nano-banana") || lower.contains("image") {
        (
            Decimal::new(150, 2),
            Decimal::new(750, 2),
            Decimal::new(3000, 2),
        )
    } else {
        return None;
    };

    let million = Decimal::from(1_000_000u64);
    let total = (Decimal::from(prompt_tokens) * prompt_per_m
        + Decimal::from(text_output_tokens) * text_per_m
        + Decimal::from(image_output_tokens) * image_per_m)
        / million;
    Some(normalize_usd(total))
}

/// OpenAI provider wrapper that captures `/v1/images/{generations,edits}` token `usage`
/// and computes USD cost while delegating chat, speech, and markup edits to `OpenAiProvider`.
pub(super) struct OpenAiMediaProvider {
    inner: OpenAiProvider,
    client: Client,
    base_url: Url,
    key: SecretString,
}

impl OpenAiMediaProvider {
    pub(super) fn new(
        inner: OpenAiProvider,
        base_url: Url,
        key: impl Into<SecretString>,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(IMAGE_HTTP_TIMEOUT)
            .read_timeout(IMAGE_HTTP_TIMEOUT)
            .build()?;
        Ok(Self {
            inner,
            client,
            base_url,
            key: key.into(),
        })
    }
}

#[derive(Deserialize)]
struct OpenAiImagesResponse {
    #[serde(default)]
    data: Vec<OpenAiImageItem>,
    #[serde(default)]
    usage: Option<OpenAiImageUsage>,
}

#[derive(Deserialize)]
struct OpenAiImageItem {
    #[serde(default)]
    b64_json: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiImageUsage {
    #[serde(default)]
    input_tokens: u32,
    #[serde(default)]
    output_tokens: u32,
    #[serde(default)]
    total_tokens: u32,
    #[serde(default)]
    output_tokens_details: Option<OpenAiOutputDetails>,
}

#[derive(Deserialize)]
struct OpenAiOutputDetails {
    #[serde(default)]
    image_tokens: u32,
    #[serde(default)]
    text_tokens: u32,
}

#[async_trait]
impl LlmProvider for OpenAiMediaProvider {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn provider(&self) -> Provider {
        self.inner.provider()
    }

    async fn credit_balance(&self) -> Result<Option<flashmind::types::CreditBalance>> {
        self.inner.credit_balance().await
    }

    async fn context_window(&self, model: &Model) -> Option<u32> {
        self.inner.context_window(model).await
    }

    async fn capabilities(&self, model: &Model) -> ModelCapabilities {
        self.inner.capabilities(model).await
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        self.inner.list_models().await
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.inner.complete(request)
    }

    fn text_to_speech(&self, request: TtsRequest) -> CompletionStream {
        self.inner.text_to_speech(request)
    }

    fn transcribe(&self, request: SttRequest) -> CompletionStream {
        self.inner.transcribe(request)
    }

    async fn list_voices(&self, model: &str) -> Option<Vec<Voice>> {
        self.inner.list_voices(model).await
    }

    fn generate_image(&self, request: ImageGenRequest) -> CompletionStream {
        if !request.input_references.is_empty() {
            return self.inner.generate_image(request);
        }

        let client = self.client.clone();
        let base_url = self.base_url.clone();
        let key = self.key.clone();
        Box::pin(async_stream::try_stream! {
            let format = request.output_format.unwrap_or(ImageOutputFormat::Png);
            let is_gpt_image = request.model.to_ascii_lowercase().contains("gpt-image");
            let mut body = Map::new();
            body.insert("model".into(), json!(request.model));
            body.insert("prompt".into(), json!(request.prompt));
            if let Some(n) = request.n {
                body.insert("n".into(), json!(n));
            }
            if let Some(size) = &request.size {
                body.insert("size".into(), json!(size.to_lowercase()));
            }
            if let Some(quality) = &request.quality {
                body.insert("quality".into(), json!(quality));
            }
            if let Some(style) = &request.style {
                body.insert("style".into(), json!(style));
            }
            if is_gpt_image {
                body.insert("output_format".into(), json!(format));
            } else {
                body.insert("response_format".into(), json!("b64_json"));
            }

            let url = join_segments(&base_url, &["images", "generations"])?;
            let response = client
                .post(url)
                .bearer_auth(key.expose_secret())
                .json(&body)
                .send()
                .await
                .context("OpenAI image generation request failed")?;
            let parsed: OpenAiImagesResponse = serde_json::from_value(read_json(response).await?)
                .context("invalid OpenAI image generation response")?;
            if parsed.data.is_empty() {
                Err(anyhow::anyhow!("OpenAI image generation returned no images"))?;
            }

            for item in parsed.data {
                let (mime, bytes) = decode_openai_item(&client, item, format).await?;
                yield StreamEvent::FileAttachment {
                    filename: String::new(),
                    media_type: mime,
                    data: bytes,
                };
            }
            if let Some(usage) = parse_openai_usage(
                &request.model,
                parsed.usage,
                request.quality.as_deref(),
                request.size.as_deref(),
            ) {
                yield StreamEvent::Usage(usage);
            }
            yield StreamEvent::Finished(FinishReason::Stop);
        })
    }

    fn edit_image(&self, mut request: ImageEditRequest) -> CompletionStream {
        let edit_boxes = std::mem::take(&mut request.edit_boxes);
        let base_image = request.images.first().cloned();
        let output_format = request.output_format;
        let client = self.client.clone();
        let base_url = self.base_url.clone();
        let key = self.key.clone();

        Box::pin(async_stream::try_stream! {
            if !(1..=16).contains(&request.images.len()) {
                Err(anyhow::anyhow!("OpenAI image edits require 1 to 16 images"))?;
            }
            if request.aspect_ratio.is_some() {
                Err(anyhow::anyhow!(
                    "OpenAI image edits use --size WIDTHxHEIGHT instead of --aspect-ratio"
                ))?;
            }
            if !edit_boxes.is_empty() {
                validate_edit_boxes(&edit_boxes).map_err(anyhow::Error::msg)?;
                if base_image.is_none() {
                    Err(anyhow::anyhow!("edit_boxes requires at least one input image"))?;
                }
            }

            let images: Vec<_> = request
                .images
                .iter()
                .map(|image| json!({ "image_url": image }))
                .collect();
            let format = request.output_format.unwrap_or(ImageOutputFormat::Png);
            let mut body = Map::new();
            body.insert("model".into(), json!(request.model));
            body.insert("prompt".into(), json!(request.prompt));
            body.insert("images".into(), json!(images));
            body.insert("output_format".into(), json!(format));
            if let Some(mask) = request.mask {
                body.insert("mask".into(), json!({ "image_url": mask }));
            }
            if let Some(size) = &request.resolution {
                body.insert("size".into(), json!(size.to_lowercase()));
            }
            if let Some(quality) = &request.quality {
                body.insert("quality".into(), json!(quality));
            }

            let url = join_segments(&base_url, &["images", "edits"])?;
            let response = client
                .post(url)
                .bearer_auth(key.expose_secret())
                .json(&body)
                .send()
                .await
                .context("OpenAI image edit request failed")?;
            let parsed: OpenAiImagesResponse = serde_json::from_value(read_json(response).await?)
                .context("invalid OpenAI image edit response")?;
            if parsed.data.is_empty() {
                Err(anyhow::anyhow!("OpenAI image edit returned no images"))?;
            }

            for item in parsed.data {
                let (mut mime, mut data) = decode_openai_item(&client, item, format).await?;
                if !edit_boxes.is_empty()
                    && let Some(base_url) = &base_image
                {
                    let base = load_picture_bytes(&client, base_url).await?;
                    let boxes = edit_boxes.clone();
                    let (stitched, stitched_mime) = run_image_work(move || {
                        stitch_edit_boxes(&base.1, &data, &boxes, output_format)
                    })
                    .await
                    .context("edit_boxes stitch task failed")??;
                    data = stitched;
                    mime = stitched_mime.to_owned();
                }
                yield StreamEvent::FileAttachment {
                    filename: String::new(),
                    media_type: mime,
                    data,
                };
            }
            if let Some(usage) = parse_openai_usage(
                &request.model,
                parsed.usage,
                request.quality.as_deref(),
                request.resolution.as_deref(),
            ) {
                yield StreamEvent::Usage(usage);
            }
            yield StreamEvent::Finished(FinishReason::Stop);
        })
    }

    fn edit_image_with_options(
        &self,
        request: ImageEditRequest,
        options: ImageEditOptions,
    ) -> CompletionStream {
        if options.markup.is_some() || !options.image_edit_details.is_empty() {
            return self.inner.edit_image_with_options(request, options);
        }
        self.edit_image(request)
    }

    fn generate_video(&self, request: VideoGenRequest) -> CompletionStream {
        self.inner.generate_video(request)
    }
}

async fn decode_openai_item(
    client: &Client,
    item: OpenAiImageItem,
    format: ImageOutputFormat,
) -> Result<(String, Vec<u8>)> {
    if let Some(b64) = item.b64_json {
        let data = STANDARD
            .decode(b64.trim())
            .context("invalid edited image base64 data")?;
        return Ok((format.media_type().to_owned(), data));
    }
    if let Some(url) = item.url {
        return load_picture_bytes(client, &url).await;
    }
    bail!("OpenAI image response contained neither b64_json nor url")
}

fn parse_openai_usage(
    model: &str,
    usage: Option<OpenAiImageUsage>,
    quality: Option<&str>,
    size: Option<&str>,
) -> Option<TokenUsage> {
    if let Some(u) = usage {
        let total = if u.total_tokens > 0 {
            u.total_tokens
        } else {
            u.input_tokens.saturating_add(u.output_tokens)
        };
        if u.input_tokens > 0 || u.output_tokens > 0 || total > 0 {
            let (image_tokens, text_tokens) = match u.output_tokens_details {
                Some(d) if d.image_tokens > 0 || d.text_tokens > 0 => {
                    (d.image_tokens, d.text_tokens)
                }
                _ => (u.output_tokens, 0),
            };
            return Some(TokenUsage {
                billed_usd: estimate_openai_image_usd(
                    model,
                    u.input_tokens,
                    text_tokens,
                    image_tokens,
                    quality,
                    size,
                ),
                response_model: Some(model.to_owned()),
                provider: Some("openai".into()),
                prompt_tokens: u.input_tokens,
                completion_tokens: u.output_tokens,
                total_tokens: total,
                ..TokenUsage::default()
            });
        }
    }

    let flat = estimate_openai_flat_usd(model, quality, size)?;
    Some(TokenUsage {
        billed_usd: Some(flat),
        response_model: Some(model.to_owned()),
        provider: Some("openai".into()),
        ..TokenUsage::default()
    })
}

fn estimate_openai_image_usd(
    model: &str,
    input_tokens: u32,
    text_output_tokens: u32,
    image_output_tokens: u32,
    quality: Option<&str>,
    size: Option<&str>,
) -> Option<Decimal> {
    let lower = model.to_ascii_lowercase();
    let (in_per_m, text_per_m, img_per_m) = if lower.contains("gpt-image-2.") {
        (
            Decimal::new(800, 2),
            Decimal::new(800, 2),
            Decimal::new(3000, 2),
        )
    } else if lower.contains("gpt-image-1-mini") {
        (
            Decimal::new(200, 2),
            Decimal::new(200, 2),
            Decimal::new(800, 2),
        )
    } else if lower.contains("gpt-image-1") {
        (
            Decimal::new(500, 2),
            Decimal::new(1000, 2),
            Decimal::new(4000, 2),
        )
    } else {
        return estimate_openai_flat_usd(model, quality, size);
    };

    let million = Decimal::from(1_000_000u64);
    let total = (Decimal::from(input_tokens) * in_per_m
        + Decimal::from(text_output_tokens) * text_per_m
        + Decimal::from(image_output_tokens) * img_per_m)
        / million;
    Some(normalize_usd(total))
}

fn estimate_openai_flat_usd(
    model: &str,
    quality: Option<&str>,
    size: Option<&str>,
) -> Option<Decimal> {
    let lower = model.to_ascii_lowercase();
    if lower.contains("dall-e-3") {
        let hd = quality.is_some_and(|q| q.eq_ignore_ascii_case("hd"));
        let wide = size.is_some_and(|s| s != "1024x1024");
        let cents = match (hd, wide) {
            (false, false) => 4,
            (false, true) | (true, false) => 8,
            (true, true) => 12,
        };
        return Some(Decimal::new(cents, 2).normalize());
    }
    None
}

pub(super) fn normalize_usd(cost: Decimal) -> Decimal {
    cost.round_dp(6).normalize()
}

fn join_segments(base: &Url, segments: &[&str]) -> Result<Url> {
    let mut url = base.clone();
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("invalid base URL"))?;
        path.pop_if_empty();
        for seg in segments {
            path.push(seg);
        }
    }
    Ok(url)
}

pub(super) async fn read_json(response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    let mut data = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.context("cannot read image response")?;
        ensure!(
            chunk.len() <= MAX_RESPONSE_BYTES.saturating_sub(data.len()),
            "response exceeds 32 MiB"
        );
        data.extend_from_slice(&chunk);
    }
    ensure!(
        status.is_success(),
        "request failed ({status}): {}",
        String::from_utf8_lossy(&data)
    );
    serde_json::from_slice(&data).context("invalid response")
}

pub(super) async fn load_picture_bytes(client: &Client, url: &str) -> Result<(String, Vec<u8>)> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (mime, encoded) = rest
            .split_once(";base64,")
            .context("expected base64 data URL")?;
        let bytes = STANDARD
            .decode(encoded.trim())
            .context("invalid base64 image data")?;
        return Ok((mime.to_owned(), bytes));
    }

    let response = client
        .get(url)
        .send()
        .await
        .context("cannot fetch image URL")?;
    let status = response.status();
    ensure!(status.is_success(), "image download failed ({status})");
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("image/png")
        .to_owned();
    let mut data = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.context("cannot read downloaded image")?;
        ensure!(
            chunk.len() <= MAX_RESPONSE_BYTES.saturating_sub(data.len()),
            "downloaded image exceeds 32 MiB"
        );
        data.extend_from_slice(&chunk);
    }
    Ok((mime, data))
}

/// Venice media provider wrapper that populates `ModelInfo.name` from Venice's
/// `model_spec.name` and hides models marked `offline: true`.
pub(super) struct VeniceMediaProvider {
    inner: OpenAiProvider,
    http: Client,
    url: String,
    key: SecretString,
}

impl VeniceMediaProvider {
    pub(super) fn new(
        inner: OpenAiProvider,
        url: &str,
        key: impl Into<SecretString>,
    ) -> Result<Self> {
        let http = thingy_proto::https::client()
            .timeout(crate::agent::venice::VENICE_LIST_TIMEOUT)
            .build()
            .context("building Venice media catalog client")?;
        Ok(Self {
            inner,
            http,
            url: url.trim_end_matches('/').to_owned(),
            key: key.into(),
        })
    }
}

#[async_trait]
impl LlmProvider for VeniceMediaProvider {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn provider(&self) -> Provider {
        self.inner.provider()
    }

    async fn context_window(&self, model: &Model) -> Option<u32> {
        self.inner.context_window(model).await
    }

    async fn capabilities(&self, model: &Model) -> ModelCapabilities {
        self.inner.capabilities(model).await
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let (listed, specs) = tokio::join!(
            self.inner.list_models(),
            crate::agent::venice::read_venice_specs(&self.http, &self.url, &self.key, "all"),
        );
        let mut listed = listed?;
        match specs {
            Ok(specs) => {
                listed.retain_mut(|info| {
                    if let Some(spec) = specs.get(&info.id) {
                        if spec.offline {
                            return false;
                        }
                        if info.name.is_none() {
                            info.name = spec.name.clone();
                        }
                    }
                    true
                });
            }
            Err(error) => {
                log::warn!("media: unable to read Venice model_spec names: {error:#}");
            }
        }
        Some(listed)
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        self.inner.complete(request)
    }

    fn text_to_speech(&self, request: TtsRequest) -> CompletionStream {
        self.inner.text_to_speech(request)
    }

    fn transcribe(&self, request: SttRequest) -> CompletionStream {
        self.inner.transcribe(request)
    }

    async fn list_voices(&self, model: &str) -> Option<Vec<Voice>> {
        self.inner.list_voices(model).await
    }

    fn generate_image(&self, request: ImageGenRequest) -> CompletionStream {
        self.inner.generate_image(request)
    }

    fn edit_image(&self, request: ImageEditRequest) -> CompletionStream {
        self.inner.edit_image(request)
    }

    fn generate_video(&self, request: VideoGenRequest) -> CompletionStream {
        self.inner.generate_video(request)
    }
}
