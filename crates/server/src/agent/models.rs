//! The server's default model, the other models it knows and the ones Auto may pick.

use crate::protocol::Models;
use flashmind::types::{LlmProvider, Model, ModelInfo, ProviderPreferences, ReasoningLevel};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use std::{collections::HashMap, iter};

pub struct ModelChoices {
    /// The server default first, then the configured choices.
    choices: Vec<Choice>,
    /// Provider routing for models that do not use the server's own.
    routing: HashMap<Model, ProviderPreferences>,
    /// The offered models Jev may pick per prompt, in choice order.
    auto: Vec<AutoModel>,
}

/// A model Jev may pick, with what it is good for.
pub struct AutoModel {
    pub model: Model,
    pub name: String,
    pub when: String,
}

struct Choice {
    model: Model,
    name: String,
    input_price: Option<f64>,
    output_price: Option<f64>,
}

#[cfg(test)]
impl ModelChoices {
    /// Offers `model` besides the ones already offered.
    pub(crate) fn offering(mut self, model: Model) -> Self {
        self.choices.push(Choice {
            name: model.name().to_owned(),
            model,
            input_price: None,
            output_price: None,
        });
        self
    }
}

impl ModelChoices {
    /// Only the default.
    pub fn only(default: Model) -> Self {
        Self {
            choices: vec![Choice {
                name: default.name().to_owned(),
                model: default,
                input_price: None,
                output_price: None,
            }],
            routing: HashMap::new(),
            auto: Vec::new(),
        }
    }

    /// Looks up names, prices and vision; unlisted choices are dropped, or kept unpriced without a list.
    pub async fn resolve(
        provider: &dyn LlmProvider,
        default: Model,
        configured: Vec<Model>,
    ) -> Self {
        let listed = provider.list_models().await;

        if listed.is_none() && !configured.is_empty() {
            log::warn!("the provider lists no models; model choices are unpriced");
        }

        let mut choices = Vec::new();

        for (model, is_default) in
            iter::once((default, true)).chain(configured.into_iter().map(|model| (model, false)))
        {
            if choices.iter().any(|c: &Choice| c.model == model) {
                continue;
            }

            let info = listed
                .as_deref()
                .and_then(|list| list.iter().find(|info| info.id == model.name()));
            let choice = match info {
                Some(info) => Choice::listed(model, info),
                None if listed.is_some() && !is_default => {
                    log::warn!("model choice not offered by the provider; model={model}");
                    continue;
                }
                None => Choice {
                    name: model.name().to_owned(),
                    model,
                    input_price: None,
                    output_price: None,
                },
            };
            choices.push(choice);
        }
        Self {
            choices,
            routing: HashMap::new(),
            auto: Vec::new(),
        }
    }

    /// Routes these models with their own provider preferences.
    pub fn with_routing(mut self, routing: HashMap<Model, ProviderPreferences>) -> Self {
        self.routing = routing;
        self
    }

    /// Lets Jev pick among these models; unoffered ones are dropped with a warning.
    pub fn with_auto(mut self, mut described: HashMap<Model, String>) -> Self {
        self.auto = self
            .choices
            .iter()
            .filter_map(|choice| {
                described.remove(&choice.model).map(|when| AutoModel {
                    model: choice.model.clone(),
                    name: choice.name.clone(),
                    when,
                })
            })
            .collect();
        for model in described.keys() {
            log::warn!("auto model is not a model choice; model={model}");
        }

        self
    }

    /// The models Jev may pick, empty when Auto is unavailable.
    pub fn auto(&self) -> &[AutoModel] {
        &self.auto
    }

    /// The display name of an offered model.
    pub fn name_of(&self, model: &Model) -> Option<&str> {
        self.choices
            .iter()
            .find(|choice| &choice.model == model)
            .map(|choice| choice.name.as_str())
    }

    /// The provider routing for `model`, when it has its own.
    pub fn routing(&self, model: &Model) -> Option<&ProviderPreferences> {
        self.routing.get(model)
    }

    /// Every offered model.
    pub fn all(&self) -> impl Iterator<Item = &Model> {
        self.choices.iter().map(|choice| &choice.model)
    }

    pub fn default_model(&self) -> &Model {
        &self.choices[0].model
    }

    /// The cheapest offered model; unpriced ones last, the default when none is priced.
    pub fn cheapest(&self) -> &Model {
        self.choices
            .iter()
            .filter_map(|choice| {
                let price = choice.input_price? + choice.output_price?;
                Some((price, &choice.model))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or_else(|| self.default_model(), |(_, model)| model)
    }

    pub fn find(&self, id: &str) -> Option<&Model> {
        self.choices
            .iter()
            .map(|choice| &choice.model)
            .find(|model| model.to_string() == id)
    }

    /// What older apps' pickers read: no choices, which hides the picker, and the
    /// server's model and thinking.
    pub fn for_picker(&self, model: &Model, thinking: ReasoningLevel) -> Models {
        Models {
            choices: Vec::new(),
            selected: model.to_string(),
            thinking,
            auto: !self.auto.is_empty(),
            auto_available: false,
        }
    }
}

impl Choice {
    fn listed(model: Model, info: &ModelInfo) -> Self {
        Self {
            name: info
                .name
                .as_deref()
                .map_or_else(|| model.name().to_owned(), short_name),
            input_price: per_million(info.pricing.prompt),
            output_price: per_million(info.pricing.completion),
            model,
        }
    }
}

/// A listed name without its maker: "OpenAI: GPT-6 Luna" reads "GPT-6 Luna".
fn short_name(name: &str) -> String {
    name.split_once(": ")
        .map_or(name, |(_, short)| short)
        .to_owned()
}

/// A per-token price as USD per million tokens.
fn per_million(price: Option<Decimal>) -> Option<f64> {
    (price? * Decimal::from(1_000_000)).to_f64()
}

#[cfg(test)]
#[path = "../tests/agent_models.rs"]
mod tests;
