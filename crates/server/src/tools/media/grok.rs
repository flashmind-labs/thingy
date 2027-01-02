//! Grok Imagine on a person's own Grok plan. Flashmind's xAI provider refuses pictures for a
//! subscription, and the plan's endpoint answers only with the CLI's headers.

use super::providers::{load_picture_bytes, read_json};
use crate::agent::{
    auth::{grok, grok::GrokTokens},
    images::run_image_work,
    provider::{GROK_LIMIT_REACHED, GROK_PLAN_REFUSED},
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use flashmind::{
    llm::responses::AccessTokenSource,
    types::{
        CompletionRequest, CompletionStream, FinishReason, ImageEditRequest, ImageGenRequest,
        LlmProvider, ModelCapabilities, ModelInfo, ModelPricing, Provider, StreamEvent,
        llm::ImageModelCapabilities, stitch_edit_boxes, validate_edit_boxes,
    },
};
use futures::{StreamExt, stream};
use reqwest::{Client, StatusCode};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(180);
const MAX_EDIT_PICTURES: usize = 5;
/// The newest first, which a call that names none runs on.
const MODELS: [(&str, &str); 2] = [
    ("grok-imagine-image-2.0", "Grok Imagine 2.0"),
    ("grok-imagine-image", "Grok Imagine"),
];

/// What the plan's picture models are, as it lists none itself.
pub(super) fn models() -> Vec<ModelInfo> {
    let model = |(id, name): (&str, &str)| ModelInfo {
        id: id.to_owned(),
        name: Some(name.to_owned()),
        created_at: None,
        context_length: None,
        max_completion_tokens: None,
        capabilities: ModelCapabilities {
            images: true,
            image_generation: true,
            ..Default::default()
        },
        categories: Vec::new(),
        pricing: ModelPricing::default(),
        image: ImageModelCapabilities {
            editing: true,
            max_edit_images: u32::try_from(MAX_EDIT_PICTURES).ok(),
            ..Default::default()
        },
        video: Default::default(),
    };

    MODELS.into_iter().map(model).collect()
}

#[derive(Clone)]
pub(crate) struct GrokPictures {
    client: Client,
    /// The plan's API base.
    base: String,
    tokens: Arc<GrokTokens>,
}

impl GrokPictures {
    pub(crate) fn new(client: Client, inference: &str, tokens: Arc<GrokTokens>) -> Self {
        Self {
            client,
            base: inference.to_owned(),
            tokens,
        }
    }

    /// The pictures of one request, as their types and bytes.
    async fn ask(&self, path: &str, body: Value) -> Result<Vec<(String, Vec<u8>)>> {
        let token = self.tokens.access_token().await?;
        let response = self
            .client
            .post(format!("{}/{path}", self.base))
            .headers(grok::cli_headers())
            .bearer_auth(token.expose_secret())
            .timeout(TIMEOUT)
            .json(&body)
            .send()
            .await
            .context("reaching xAI")?;

        match response.status() {
            StatusCode::FORBIDDEN => bail!(GROK_PLAN_REFUSED),
            StatusCode::TOO_MANY_REQUESTS => bail!(GROK_LIMIT_REACHED),
            _ => {}
        }

        let reply = read_json(response).await?;
        let mut pictures = Vec::new();

        for item in reply["data"].as_array().into_iter().flatten() {
            let encoded = item["b64_json"].as_str().context("xAI sent no picture")?;
            let bytes = STANDARD.decode(encoded).context("reading xAI's picture")?;
            let format = image::guess_format(&bytes).context("reading xAI's picture")?;
            pictures.push((format.to_mime_type().to_owned(), bytes));
        }

        ensure!(!pictures.is_empty(), "xAI sent no picture");
        Ok(pictures)
    }

    async fn generate(&self, request: ImageGenRequest) -> Result<Vec<(String, Vec<u8>)>> {
        ensure!(
            request.output_format.is_none() && request.style.is_none(),
            "Grok Imagine takes no output format or style."
        );
        let mut body = json!({
            "model": request.model,
            "prompt": request.prompt,
            "response_format": "b64_json",
        });
        let options = [
            ("n", request.n.map(Value::from)),
            ("aspect_ratio", request.aspect_ratio.map(Value::from)),
            (
                "resolution",
                request.size.map(|size| size.to_ascii_lowercase().into()),
            ),
            ("quality", request.quality.map(Value::from)),
        ];
        set(&mut body, options);

        self.ask("images/generations", body).await
    }

    async fn edit(&self, request: ImageEditRequest) -> Result<Vec<(String, Vec<u8>)>> {
        ensure!(
            request.mask.is_none() && request.output_format.is_none(),
            "Grok Imagine takes no mask or output format."
        );
        ensure!(
            (1..=MAX_EDIT_PICTURES).contains(&request.images.len()),
            "Grok Imagine edits one to five pictures."
        );

        if !request.edit_boxes.is_empty() {
            validate_edit_boxes(&request.edit_boxes).map_err(anyhow::Error::msg)?;
        }

        let mut body = json!({
            "model": request.model,
            "prompt": request.prompt,
            "response_format": "b64_json",
        });
        let references: Vec<Value> = request
            .images
            .iter()
            .map(|url| json!({ "url": url, "type": "image_url" }))
            .collect();

        match references.as_slice() {
            [one] => body["image"] = one.clone(),
            _ => body["images"] = references.into(),
        }

        let options = [
            ("aspect_ratio", request.aspect_ratio.map(Value::from)),
            (
                "resolution",
                request
                    .resolution
                    .map(|size| size.to_ascii_lowercase().into()),
            ),
            ("quality", request.quality.map(Value::from)),
        ];
        set(&mut body, options);

        let mut pictures = self.ask("images/edits", body).await?;

        // Only what is inside the boxes changes.
        if !request.edit_boxes.is_empty() {
            let first = request.images.first().context("no picture to edit")?;
            let (_, base) = load_picture_bytes(&self.client, first).await?;

            for (media_type, data) in &mut pictures {
                let (base, edited) = (base.clone(), std::mem::take(data));
                let boxes = request.edit_boxes.clone();
                let stitched =
                    run_image_work(move || stitch_edit_boxes(&base, &edited, &boxes, None));
                let (stitched, stitched_type) = stitched.await??;
                *data = stitched;
                *media_type = stitched_type.to_owned();
            }
        }

        Ok(pictures)
    }
}

/// Puts the options the caller gave into `body`.
fn set<const N: usize>(body: &mut Value, options: [(&str, Option<Value>); N]) {
    for (name, value) in options {
        if let Some(value) = value {
            body[name] = value;
        }
    }
}

/// `pictures` as a provider streams them. No usage is reported: xAI sends a cost figure, and
/// whether the plan or the account pays it is not known.
fn streamed(
    pictures: impl Future<Output = Result<Vec<(String, Vec<u8>)>>> + Send + 'static,
) -> CompletionStream {
    let events = |pictures: Result<Vec<(String, Vec<u8>)>>| {
        let events = match pictures {
            Ok(pictures) => pictures
                .into_iter()
                .map(|(media_type, data)| {
                    Ok(StreamEvent::FileAttachment {
                        filename: String::new(),
                        media_type,
                        data,
                    })
                })
                .chain([Ok(StreamEvent::Finished(FinishReason::Stop))])
                .collect(),
            Err(error) => vec![Err(error)],
        };

        stream::iter(events)
    };

    Box::pin(stream::once(pictures).flat_map(events))
}

#[async_trait]
impl LlmProvider for GrokPictures {
    fn name(&self) -> &str {
        "grok"
    }

    fn provider(&self) -> Provider {
        Provider::Custom("grok".into())
    }

    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        Some(models())
    }

    fn complete(&self, _request: CompletionRequest) -> CompletionStream {
        Box::pin(stream::once(async {
            Err(anyhow::anyhow!("Grok pictures answer no chat"))
        }))
    }

    fn generate_image(&self, request: ImageGenRequest) -> CompletionStream {
        let pictures = self.clone();

        // References make it an edit.
        if !request.input_references.is_empty() {
            let request = ImageEditRequest {
                model: request.model,
                prompt: request.prompt,
                images: request.input_references,
                resolution: request.size,
                aspect_ratio: request.aspect_ratio,
                quality: request.quality,
                mask: None,
                output_format: request.output_format,
                edit_boxes: Vec::new(),
            };
            return self.edit_image(request);
        }

        streamed(async move { pictures.generate(request).await })
    }

    fn edit_image(&self, request: ImageEditRequest) -> CompletionStream {
        let pictures = self.clone();
        streamed(async move { pictures.edit(request).await })
    }
}
