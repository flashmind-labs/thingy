//! Venice as a chat provider. Only the models Venice marks private run: it passes the
//! others on to their makers, who may keep what they are sent.

use super::forward::forward_llm;
use crate::cached::Cached;
use anyhow::{Context, Result, anyhow};
use flashmind::{
    llm::{OpenAiCompatProfile, OpenAiProvider},
    types::{CompletionRequest, CompletionStream, LlmProvider, ModelInfo, Provider},
};
use futures::StreamExt;
use secrecy::{ExposeSecret, SecretString};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Why a completion on a model Venice does not mark private is refused.
pub(crate) const NOT_PRIVATE: &str =
    "Venice does not list this as a private model, so it was not asked. Pick another model.";

/// How long the private models read last are trusted before a completion reads them again.
const PRIVATE_FOR: Duration = Duration::from_secs(60 * 60);
pub(crate) const VENICE_LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// Human-readable display name and availability flags from Venice `model_spec`.
#[derive(Clone, Debug)]
pub(crate) struct VeniceModelSpec {
    pub(crate) name: Option<String>,
    pub(crate) is_private: bool,
    pub(crate) offline: bool,
}

/// Reads `model_spec` metadata (`name`, `privacy`, `offline`) from Venice `/models?type={kind}`.
pub(crate) async fn read_venice_specs(
    http: &reqwest::Client,
    url: &str,
    key: &SecretString,
    kind: &str,
) -> Result<HashMap<String, VeniceModelSpec>> {
    let listing: Listing = http
        .get(format!("{}/models?type={kind}", url.trim_end_matches('/')))
        .bearer_auth(key.expose_secret())
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(listing
        .data
        .into_iter()
        .map(|model| {
            let name = model
                .model_spec
                .name
                .map(|raw| raw.trim().to_owned())
                .filter(|raw| !raw.is_empty());
            (
                model.id,
                VeniceModelSpec {
                    name,
                    is_private: model.model_spec.privacy == Privacy::Private,
                    offline: model.model_spec.offline,
                },
            )
        })
        .collect())
}

pub(crate) struct VeniceChat {
    inner: Arc<dyn LlmProvider>,
    private: Arc<PrivateModels>,
}

/// The models Venice marks private, with their human-readable `model_spec.name`.
struct PrivateModels {
    url: String,
    key: SecretString,
    http: reqwest::Client,
    kept: Cached<Arc<HashMap<String, Option<String>>>>,
}

#[derive(serde::Deserialize)]
struct Listing {
    data: Vec<Listed>,
}

#[derive(serde::Deserialize)]
struct Listed {
    id: String,
    #[serde(default)]
    model_spec: Spec,
}

#[derive(Default, serde::Deserialize)]
struct Spec {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    privacy: Privacy,
    #[serde(default)]
    offline: bool,
}

#[derive(Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Privacy {
    Private,
    #[default]
    #[serde(other)]
    Other,
}

impl PrivateModels {
    /// The map of private model ids to display names, refreshed when older than `lasts`.
    async fn get(&self, lasts: Duration) -> Option<Arc<HashMap<String, Option<String>>>> {
        let read = async {
            match self.read().await {
                Ok(private) => Some(Arc::new(private)),
                Err(error) => {
                    log::warn!("unable to list Venice's models: {error:#}");
                    None
                }
            }
        };

        self.kept.get(lasts, read).await
    }

    async fn read(&self) -> Result<HashMap<String, Option<String>>> {
        let specs = read_venice_specs(&self.http, &self.url, &self.key, "text").await?;
        Ok(specs
            .into_iter()
            .filter(|(_, spec)| spec.is_private && !spec.offline)
            .map(|(id, spec)| (id, spec.name))
            .collect())
    }
}

impl VeniceChat {
    pub(crate) fn connect(key: &SecretString, url: &str) -> Result<Self> {
        let client = OpenAiProvider::builder(url)
            .profile(OpenAiCompatProfile::Venice)
            .provider(Provider::Custom("venice".to_owned()))
            .api_key(key.expose_secret())
            // Venice adds a system prompt of its own unless a request says not to, and has
            // no use for who asks.
            .transform_body(|body, _| {
                if let Some(fields) = body.as_object_mut() {
                    fields.remove("user");
                }

                body["venice_parameters"]["include_venice_system_prompt"] =
                    serde_json::Value::Bool(false);
            })
            .build()?;
        let http = thingy_proto::https::client()
            .timeout(VENICE_LIST_TIMEOUT)
            .build()
            .context("building the Venice client")?;

        Ok(Self {
            inner: Arc::new(client),
            private: Arc::new(PrivateModels {
                url: url.trim_end_matches('/').to_owned(),
                key: key.clone(),
                http,
                kept: Cached::default(),
            }),
        })
    }
}

forward_llm!(VeniceChat {
    async fn list_models(&self) -> Option<Vec<ModelInfo>> {
        let (listed, private) =
            tokio::join!(self.inner.list_models(), self.private.get(Duration::ZERO));
        let (mut listed, private) = (listed?, private?);
        listed.retain_mut(|info| {
            let Some(spec_name) = private.get(&info.id) else {
                return false;
            };
            if info.name.is_none() {
                info.name = spec_name.clone();
            }
            true
        });

        Some(listed)
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let inner = self.inner.clone();
        let private = self.private.clone();

        Box::pin(async_stream::stream! {
            let name = request.model.name();
            let listed = private.get(PRIVATE_FOR).await;

            if !listed.is_some_and(|private| private.contains_key(name)) {
                yield Err(anyhow!(NOT_PRIVATE));
                return;
            }

            let mut stream = inner.complete(request);

            while let Some(event) = stream.next().await {
                yield event;
            }
        })
    }
});
