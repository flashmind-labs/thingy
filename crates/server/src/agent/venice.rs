//! Venice as a chat provider. Only the models Venice marks private run: it passes the
//! others on to their makers, who may keep what they are sent.

use super::forward::forward_llm;
use crate::cached::Cached;
use anyhow::{Context, Result, anyhow};
use flashmind::{
    llm::{OpenAiCompatProfile, OpenAiProvider},
    types::{CompletionRequest, CompletionStream, LlmProvider, Model, ModelInfo, Provider},
};
use futures::StreamExt;
use secrecy::{ExposeSecret, SecretString};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::time::timeout;

/// The provider part of a Venice model id, as in `venice:<model>`.
pub(crate) const PROVIDER: &str = "venice";
pub(crate) const MODEL_PREFIX: &str = "venice:";

/// Why a completion on a model Venice does not mark private is refused.
pub(crate) const NOT_PRIVATE: &str =
    "Venice does not list this as a private model, so it was not asked. Pick another model.";

/// How long the private models read last are trusted before a completion reads them again.
const PRIVATE_FOR: Duration = Duration::from_secs(60 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn is_venice(model: &Model) -> bool {
    matches!(&model.provider, Provider::Custom(name) if name == PROVIDER)
}

/// Venice's own API address.
pub(crate) fn default_url() -> &'static str {
    OpenAiCompatProfile::Venice
        .default_url()
        .expect("the Venice profile names its address")
}

pub(crate) struct VeniceChat {
    inner: Arc<dyn LlmProvider>,
    private: Arc<PrivateModels>,
}

/// The models Venice marks private, as it last listed them.
struct PrivateModels {
    url: String,
    key: SecretString,
    http: reqwest::Client,
    kept: Cached<Arc<HashSet<String>>>,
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
    privacy: Privacy,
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
    /// The set, read again when older than `lasts`; `None` when it was never read.
    async fn get(&self, lasts: Duration) -> Option<Arc<HashSet<String>>> {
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

    async fn read(&self) -> Result<HashSet<String>> {
        let listing: Listing = self
            .http
            .get(format!("{}/models?type=text", self.url))
            .bearer_auth(self.key.expose_secret())
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let private = listing
            .data
            .into_iter()
            .filter(|model| model.model_spec.privacy == Privacy::Private);

        Ok(private.map(|model| model.id).collect())
    }
}

impl VeniceChat {
    pub(crate) fn connect(key: &SecretString, url: &str) -> Result<Self> {
        let client = OpenAiProvider::builder(url)
            .profile(OpenAiCompatProfile::Venice)
            .provider(Provider::Custom(PROVIDER.to_owned()))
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
            .timeout(LIST_TIMEOUT)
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
        // Startup and the model pickers wait for this.
        let listing = async {
            tokio::join!(self.inner.list_models(), self.private.get(Duration::ZERO))
        };
        let Ok((listed, private)) = timeout(LIST_TIMEOUT, listing).await else {
            log::warn!("listing Venice's models took too long");
            return None;
        };
        let (mut listed, private) = (listed?, private?);
        listed.retain(|info| private.contains(&info.id));

        Some(listed)
    }

    fn complete(&self, request: CompletionRequest) -> CompletionStream {
        let inner = self.inner.clone();
        let private = self.private.clone();

        Box::pin(async_stream::stream! {
            let name = request.model.name();
            let listed = private.get(PRIVATE_FOR).await;

            if !listed.is_some_and(|private| private.contains(name)) {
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
