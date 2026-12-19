//! The endpoints OpenRouter serves a model on, for picking providers in
//! Settings: its per-model endpoints list, marked with its zero data
//! retention list.

use crate::protocol::ModelEndpoint;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{collections::HashSet, time::Duration};

const API: &str = "https://openrouter.ai/api/v1";
const TIMEOUT: Duration = Duration::from_secs(15);

/// The endpoints serving `model`, an OpenRouter id such as `vendor/model`.
/// Both lists are public. Without the zero data retention list, each
/// endpoint's `zdr` is unknown.
pub async fn fetch(model: &str) -> Result<Vec<ModelEndpoint>> {
    let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
    let endpoints = async {
        http.get(format!("{API}/models/{model}/endpoints"))
            .send()
            .await?
            .error_for_status()?
            .json::<EndpointsReply>()
            .await
    };
    let zdr = async {
        http.get(format!("{API}/endpoints/zdr"))
            .send()
            .await?
            .error_for_status()?
            .json::<ZdrReply>()
            .await
    };
    let (endpoints, zdr) = tokio::join!(endpoints, zdr);
    let endpoints =
        endpoints.with_context(|| format!("reading OpenRouter's endpoints of {model}"))?;
    let zdr = zdr
        .inspect_err(|error| {
            log::warn!("unable to read OpenRouter's zero data retention list: {error}")
        })
        .ok();

    Ok(merge(
        model,
        endpoints.data.endpoints,
        zdr.map(|zdr| zdr.data),
    ))
}

#[derive(Deserialize)]
struct EndpointsReply {
    data: EndpointsData,
}

#[derive(Deserialize)]
struct EndpointsData {
    endpoints: Vec<Endpoint>,
}

#[derive(Deserialize)]
struct ZdrReply {
    data: Vec<Endpoint>,
}

/// One endpoint as OpenRouter lists it; only what Settings shows.
#[derive(Deserialize)]
pub(crate) struct Endpoint {
    #[serde(default)]
    model_id: Option<String>,
    provider_name: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    quantization: Option<String>,
    #[serde(default)]
    supported_parameters: Vec<String>,
    #[serde(default)]
    pricing: Pricing,
    #[serde(default)]
    uptime_last_1d: Option<f64>,
    #[serde(default)]
    context_length: Option<u32>,
}

/// USD per token, as decimal text.
#[derive(Deserialize, Default)]
struct Pricing {
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    completion: Option<String>,
}

/// `endpoints` as Settings shows them, each marked by whether `zdr` lists
/// it for `model`; unknown without that list. Ordered by provider, then tag.
pub(crate) fn merge(
    model: &str,
    endpoints: Vec<Endpoint>,
    zdr: Option<Vec<Endpoint>>,
) -> Vec<ModelEndpoint> {
    let zdr: Option<HashSet<String>> = zdr.map(|list| {
        list.into_iter()
            .filter(|endpoint| endpoint.model_id.as_deref() == Some(model))
            .map(|endpoint| endpoint.tag)
            .collect()
    });
    let per_million = |price: &Option<String>| {
        price
            .as_deref()
            .and_then(|price| price.parse::<f64>().ok())
            .map(|price| price * 1_000_000.0)
    };
    let mut shown: Vec<ModelEndpoint> = endpoints
        .into_iter()
        .map(|endpoint| ModelEndpoint {
            zdr: zdr.as_ref().map(|zdr| zdr.contains(&endpoint.tag)),
            input_price: per_million(&endpoint.pricing.prompt),
            output_price: per_million(&endpoint.pricing.completion),
            tools: endpoint
                .supported_parameters
                .iter()
                .any(|name| name == "tools"),
            quantization: endpoint
                .quantization
                .filter(|quantization| !quantization.is_empty())
                .unwrap_or_else(|| "unknown".to_owned()),
            provider: endpoint.provider_name,
            tag: endpoint.tag,
            uptime: endpoint.uptime_last_1d,
            context_length: endpoint.context_length,
        })
        .collect();

    shown.sort_by(|a, b| a.provider.cmp(&b.provider).then_with(|| a.tag.cmp(&b.tag)));
    shown
}
