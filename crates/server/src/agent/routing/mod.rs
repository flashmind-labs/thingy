//! Routing among OpenRouter's providers, for every model call: the routing
//! each user saved for a model, as Settings > Models > Providers edits it.

pub mod endpoints;
mod routed;

pub use routed::Routed;

use crate::{
    protocol::{ModelPrivacy, ProviderRouting, RoutingQuantization, RoutingSort},
    store::Store,
};
use flashmind::types::{ProviderPreferences, ProviderSort, Quantization};
use std::collections::HashSet;

/// The routing a call to `model` for `user` goes out with: the user's own
/// for that model when they saved one, else the request's, with the privacy
/// they saved for every model over either. A store error
/// keeps the request's routing, so a call never fails over it.
pub async fn resolve(
    store: &Store,
    user: Option<&str>,
    model: &str,
    requested: Option<ProviderPreferences>,
    defaults: &ProviderPreferences,
) -> Option<ProviderPreferences> {
    let Some(user) = user else {
        return requested;
    };

    let routing = match store.provider_routing(user, model).await {
        Ok(Some(saved)) => Some(preferences(&saved, defaults)),
        Ok(None) => requested,
        Err(error) => {
            log::warn!("unable to read the user's provider routing: {error}; user={user}");
            requested
        }
    };

    match store.model_privacy(user).await {
        Ok(Some(privacy)) => Some(with_privacy(
            routing.unwrap_or_else(|| defaults.clone()),
            privacy,
        )),
        Ok(None) => routing,
        Err(error) => {
            log::warn!("unable to read the user's model privacy: {error}; user={user}");
            routing
        }
    }
}

/// `preferences` with the privacy a user asks of every provider.
fn with_privacy(preferences: ProviderPreferences, privacy: ModelPrivacy) -> ProviderPreferences {
    let data_collection = if privacy.deny_data_collection {
        "deny"
    } else {
        "allow"
    };

    ProviderPreferences {
        zdr: Some(privacy.zdr),
        data_collection: Some(data_collection.to_owned()),
        ..preferences
    }
}

/// The privacy `preferences` ask of a provider, as Settings shows it.
pub fn privacy(preferences: &ProviderPreferences) -> ModelPrivacy {
    ModelPrivacy {
        zdr: preferences.zdr == Some(true),
        deny_data_collection: preferences.data_collection.as_deref() == Some("deny"),
    }
}

/// A user's routing as OpenRouter takes it. What a model's routing does not
/// offer, such as data collection, stays as the server's `defaults` have it.
pub fn preferences(
    routing: &ProviderRouting,
    defaults: &ProviderPreferences,
) -> ProviderPreferences {
    ProviderPreferences {
        order: routing.order.clone(),
        only: routing.only.clone(),
        quantizations: routing
            .quantizations
            .iter()
            .map(|&quantization| Into::<Quantization>::into(Precision(quantization)))
            .collect(),
        allow_fallbacks: routing.allow_fallbacks,
        require_parameters: defaults.require_parameters,
        data_collection: defaults.data_collection.clone(),
        zdr: routing.zdr,
        sort: routing
            .sort
            .and_then(|sort| Option::<ProviderSort>::from(Sort(sort))),
        ignore: routing.ignore.clone(),
    }
}

/// OpenRouter routing as Settings shows it.
pub fn from_preferences(preferences: &ProviderPreferences) -> ProviderRouting {
    let mut quantizations = Vec::new();

    for quantization in &preferences.quantizations {
        let Precision(quantization) = Precision::from(quantization);

        if !quantizations.contains(&quantization) {
            quantizations.push(quantization);
        }
    }

    ProviderRouting {
        zdr: preferences.zdr,
        quantizations,
        sort: preferences.sort.as_ref().map(|sort| match sort {
            ProviderSort::Price => RoutingSort::Price,
            ProviderSort::Throughput => RoutingSort::Throughput,
            ProviderSort::Latency => RoutingSort::Latency,
        }),
        allow_fallbacks: preferences.allow_fallbacks,
        order: preferences.order.clone(),
        only: preferences.only.clone(),
        ignore: preferences.ignore.clone(),
    }
}

/// Why a routing cannot be saved.
pub fn refusal(routing: &ProviderRouting) -> Option<String> {
    for (list, name) in [
        (&routing.order, "preferred"),
        (&routing.only, "allowed"),
        (&routing.ignore, "ignored"),
    ] {
        let mut seen = HashSet::new();

        if let Some(twice) = list.iter().find(|provider| !seen.insert(provider.as_str())) {
            return Some(format!(
                "{twice} is listed twice among the {name} providers."
            ));
        }

        if let Some(blank) = list
            .iter()
            .find(|provider| provider.trim().is_empty() || provider.len() > 100)
        {
            return Some(format!("\"{blank}\" is not a provider name."));
        }
    }

    if let Some(both) = routing
        .only
        .iter()
        .find(|provider| routing.ignore.contains(provider))
    {
        return Some(format!("{both} cannot be both allowed and ignored."));
    }

    let mut seen = HashSet::new();

    routing
        .quantizations
        .iter()
        .find(|quantization| !seen.insert(**quantization))
        .map(|twice| {
            format!(
                "{} is listed twice in the allowed quantizations.",
                <&str>::from(twice)
            )
        })
}

/// A Settings precision, for conversions to and from OpenRouter's.
struct Precision(RoutingQuantization);

impl From<Precision> for Quantization {
    fn from(Precision(quantization): Precision) -> Self {
        match quantization {
            RoutingQuantization::Int4 => Quantization::Int4,
            RoutingQuantization::Int8 => Quantization::Int8,
            RoutingQuantization::Fp8 => Quantization::Fp8,
            RoutingQuantization::Fp16 => Quantization::Fp16,
            RoutingQuantization::Bf16 => Quantization::Bf16,
            RoutingQuantization::Fp32 => Quantization::Fp32,
            RoutingQuantization::Unknown => Quantization::Unknown,
            other @ (RoutingQuantization::Fp4 | RoutingQuantization::Fp6) => {
                Quantization::Other(Into::<&str>::into(other).to_owned())
            }
        }
    }
}

impl From<&Quantization> for Precision {
    fn from(quantization: &Quantization) -> Self {
        Self(match quantization {
            Quantization::Int4 => RoutingQuantization::Int4,
            Quantization::Int8 => RoutingQuantization::Int8,
            Quantization::Fp8 => RoutingQuantization::Fp8,
            Quantization::Fp16 => RoutingQuantization::Fp16,
            Quantization::Bf16 => RoutingQuantization::Bf16,
            Quantization::Fp32 => RoutingQuantization::Fp32,
            Quantization::Unknown => RoutingQuantization::Unknown,
            Quantization::Other(name) => name.parse().unwrap_or(RoutingQuantization::Unknown),
        })
    }
}

/// A Settings sort, for the conversion to OpenRouter's.
struct Sort(RoutingSort);

impl From<Sort> for Option<ProviderSort> {
    fn from(Sort(sort): Sort) -> Self {
        match sort {
            RoutingSort::Price => Some(ProviderSort::Price),
            RoutingSort::Throughput => Some(ProviderSort::Throughput),
            RoutingSort::Latency => Some(ProviderSort::Latency),
            RoutingSort::Unknown => None,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/agent_routing.rs"]
mod tests;
