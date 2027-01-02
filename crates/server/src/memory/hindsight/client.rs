//! The part of the Hindsight 1.4 HTTP API the provider uses. A missing bank answers 404, which
//! reads as "nothing there". Memory text is never logged.

use std::{collections::BTreeMap, time::Duration};

use anyhow::Result;
use reqwest::{Client, Method, RequestBuilder, StatusCode, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    config::HindsightServerConfig,
    memory::provider::{MemoryBackendError, MemoryBackendFailure},
    protocol::{MemoryBackendKind, SecretText},
};

/// Timeout of a call that runs no model.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Timeout of a call that runs a model: extraction of a turn, or reflect.
const MODEL_TIMEOUT: Duration = Duration::from_secs(120);
/// Timeout of recall, which a chat turn waits for.
const RECALL_TIMEOUT: Duration = Duration::from_secs(5);
/// The named retain strategy that stores a memory's text unchanged, with no model.
pub(super) const VERBATIM: &str = "verbatim_copy";
/// Above the longest memory, so one memory is never split into two units.
const VERBATIM_CHUNK_CHARS: u32 = 8_000;
/// Steers extraction of chat turns; without it the assistant's own memory calls become facts.
const RETAIN_MISSION: &str = "Record only lasting facts about the user and their life that the user themselves states or confirms. \
    Never record what the assistant did, said, recalled, saved, updated or deleted, nor requests made to it.";
const PAGE: usize = 500;
/// Most units or documents one listing reads before it fails as too large.
const MAX_LISTED: usize = 50_000;
const PROFILE_MODEL: &str = "user-profile";
const PROFILE_QUERY: &str = "List what is known about the user as short bullet points, one fact each. \
    State only what memories say and still holds. No headings, no commentary, nothing about what is missing.";

/// A stored or recalled memory unit.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Unit {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub metadata: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub mentioned_at: Option<String>,
    #[serde(default)]
    pub invalidated_at: Option<String>,
    #[serde(default)]
    pub invalidation_reason: Option<String>,
}

/// One document to retain.
#[derive(Debug, Serialize)]
pub(super) struct RetainItem {
    pub content: String,
    pub document_id: String,
    pub tags: Vec<String>,
    pub metadata: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// `Some` of [`VERBATIM`] to keep the text as it is; `None` to extract facts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<&'static str>,
}

/// Which live or archived units to list.
#[derive(Debug, Clone, Copy)]
pub(super) enum State {
    Valid,
    Invalidated,
}

#[derive(Deserialize)]
struct UnitPage {
    items: Vec<Unit>,
}

#[derive(Deserialize)]
struct Document {
    id: String,
}

#[derive(Deserialize)]
struct DocumentPage {
    items: Vec<Document>,
}

#[derive(Deserialize)]
struct Recall {
    results: Vec<Unit>,
}

#[derive(Deserialize)]
struct Reflection {
    text: String,
}

#[derive(Deserialize)]
struct MentalModel {
    #[serde(default)]
    content: Option<String>,
}

/// A client bound to one user's bank.
pub(super) struct HindsightClient {
    http: Client,
    bank_url: String,
    bank_id: String,
    api_key: SecretText,
}

impl HindsightClient {
    pub fn new(server: &HindsightServerConfig, bank_id: String) -> Result<Self> {
        let http = thingy_proto::https::client()
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|error| {
                failure(
                    MemoryBackendFailure::Rejected,
                    format!("failed to build Hindsight HTTP client: {error}"),
                )
            })?;

        Ok(Self {
            http,
            bank_url: format!(
                "{}/v1/default/banks/{bank_id}",
                server.url.trim_end_matches('/')
            ),
            bank_id,
            api_key: server.api_key.clone(),
        })
    }

    /// Creates the bank and its verbatim strategy. Hindsight ignores an unknown strategy and
    /// rewords the text, so a write must not happen before this succeeds.
    pub async fn ensure_bank(&self) -> Result<()> {
        let create = self.request(Method::PUT, "").json(&json!({}));
        self.run(create, "create bank").await?;

        let settings = json!({
            "updates": {
                "retain_mission": RETAIN_MISSION,
                "retain_strategies": {VERBATIM: {
                    "retain_extraction_mode": "chunks",
                    "retain_chunk_size": VERBATIM_CHUNK_CHARS,
                }},
            }
        });
        let configure = self.request(Method::PATCH, "/config").json(&settings);
        self.run(configure, "configure bank").await
    }

    pub async fn delete_bank(&self) -> Result<()> {
        self.find::<Value>(self.request(Method::DELETE, ""), "delete bank")
            .await?;
        Ok(())
    }

    /// Stores documents, replacing those with the same id, and waits until they are stored.
    pub async fn retain(&self, items: &[RetainItem]) -> Result<()> {
        let request = self
            .request(Method::POST, "/memories")
            .timeout(MODEL_TIMEOUT)
            .json(&json!({"items": items, "async": false}));
        self.run(request, "retain").await
    }

    /// Every fact in `state`, never the observations Hindsight derives from them.
    pub async fn units(&self, state: State) -> Result<Vec<Unit>> {
        let mut units = Vec::new();

        for kind in ["world", "experience"] {
            let mut offset = 0;

            loop {
                let request = self.request(Method::GET, "/memories/list").query(&[
                    ("type", kind.to_owned()),
                    ("state", state_name(state).to_owned()),
                    ("limit", PAGE.to_string()),
                    ("offset", offset.to_string()),
                ]);
                let Some(page) = self.find::<UnitPage>(request, "list memories").await? else {
                    break;
                };
                // A server may return fewer than asked, so only an empty page ends the list.
                let read = page.items.len();
                if read == 0 {
                    break;
                }
                units.extend(page.items);

                if units.len() > MAX_LISTED {
                    return Err(failure(
                        MemoryBackendFailure::Rejected,
                        format!("Hindsight holds more than {MAX_LISTED} memories"),
                    )
                    .into());
                }

                offset += read;
            }
        }

        Ok(units)
    }

    /// Whether the bank holds any live fact.
    pub async fn has_facts(&self) -> Result<bool> {
        for kind in ["world", "experience"] {
            let request = self.request(Method::GET, "/memories/list").query(&[
                ("type", kind),
                ("state", "valid"),
                ("limit", "1"),
            ]);
            let page = self.find::<UnitPage>(request, "list memories").await?;

            if page.is_some_and(|page| !page.items.is_empty()) {
                return Ok(true);
            }
        }

        Ok(false)
    }

    /// The unit in `state` of the one-unit document `document_id`.
    pub async fn document_unit(&self, document_id: &str, state: State) -> Result<Option<Unit>> {
        let request = self.request(Method::GET, "/memories/list").query(&[
            ("document_id", document_id),
            ("state", state_name(state)),
            ("limit", "1"),
        ]);
        let page = self.find::<UnitPage>(request, "read memory").await?;
        Ok(page.and_then(|page| page.items.into_iter().next()))
    }

    /// The unit `id`, live or archived.
    pub async fn unit(&self, id: uuid::Uuid) -> Result<Option<Unit>> {
        let request = self.request(Method::GET, &format!("/memories/{id}"));
        self.find(request, "read memory").await
    }

    /// Archives the unit `id`: it leaves recall and what is derived from it.
    pub async fn invalidate(&self, id: &str, reason: &str) -> Result<()> {
        let request = self
            .request(Method::PATCH, &format!("/memories/{id}"))
            .json(&json!({"state": "invalidated", "reason": reason}));
        self.run(request, "archive memory").await
    }

    /// Deletes a document with its units and what is derived from them.
    pub async fn delete_document(&self, id: &str) -> Result<bool> {
        let request = self.request(Method::DELETE, &format!("/documents/{id}"));
        Ok(self
            .find::<Value>(request, "delete document")
            .await?
            .is_some())
    }

    /// Ids of up to one page of documents tagged `tag`.
    pub async fn documents_tagged(&self, tag: &str) -> Result<Vec<String>> {
        let request = self.request(Method::GET, "/documents").query(&[
            ("tags", tag),
            ("tags_match", "any_strict"),
            ("limit", "100"),
        ]);
        let page = self.find::<DocumentPage>(request, "list documents").await?;
        Ok(page.map_or_else(Vec::new, |page| {
            page.items.into_iter().map(|document| document.id).collect()
        }))
    }

    /// Facts closest to `query`, best first, optionally only those tagged `tag`.
    pub async fn recall(&self, query: &str, tag: Option<&str>) -> Result<Vec<Unit>> {
        let mut body = json!({
            "query": query,
            "types": ["world", "experience"],
            "budget": "low",
            "max_tokens": 4096,
        });

        if let Some(tag) = tag {
            body["tags"] = json!([tag]);
            body["tags_match"] = json!("any_strict");
        }

        let request = self
            .request(Method::POST, "/memories/recall")
            .timeout(RECALL_TIMEOUT)
            .json(&body);
        let recall = self.find::<Recall>(request, "recall").await?;
        Ok(recall.map_or_else(Vec::new, |recall| recall.results))
    }

    /// Hindsight's own reasoned answer from the bank, `None` before the bank exists.
    pub async fn reflect(&self, question: &str) -> Result<Option<String>> {
        let request = self
            .request(Method::POST, "/reflect")
            .timeout(MODEL_TIMEOUT)
            .json(&json!({"query": question, "budget": "low", "max_tokens": 1500}));
        let reflection = self.find::<Reflection>(request, "reflect").await?;
        Ok(reflection.map(|reflection| reflection.text))
    }

    /// The text of the user profile model, `None` before it exists.
    pub async fn profile(&self) -> Result<Option<String>> {
        let request = self.request(Method::GET, &format!("/mental-models/{PROFILE_MODEL}"));
        let model = self.find::<MentalModel>(request, "read profile").await?;
        Ok(model.and_then(|model| model.content))
    }

    /// Rewrites the profile now, so it does not keep what was just removed until the next
    /// scheduled refresh.
    pub async fn refresh_profile(&self) -> Result<()> {
        let path = format!("/mental-models/{PROFILE_MODEL}/refresh");
        self.find::<Value>(self.request(Method::POST, &path), "refresh profile")
            .await?;
        Ok(())
    }

    /// Creates the user profile model once; Hindsight then keeps it current.
    pub async fn ensure_profile(&self) -> Result<()> {
        let request = self.request(Method::GET, &format!("/mental-models/{PROFILE_MODEL}"));

        if self
            .find::<MentalModel>(request, "read profile")
            .await?
            .is_some()
        {
            return Ok(());
        }

        let create = self.request(Method::POST, "/mental-models").json(&json!({
            "id": PROFILE_MODEL,
            "name": "user profile",
            "source_query": PROFILE_QUERY,
            "max_tokens": 500,
            "trigger": {"refresh_after_consolidation": true, "min_refresh_interval_seconds": 600},
        }));
        self.run(create, "create profile").await
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.bank_url))
            .bearer_auth(self.api_key.expose())
    }

    /// Sends a call that must succeed.
    async fn run(&self, request: RequestBuilder, action: &'static str) -> Result<()> {
        match self.find::<Value>(request, action).await? {
            Some(_) => Ok(()),
            None => Err(self.status_error(StatusCode::NOT_FOUND, action).into()),
        }
    }

    /// Sends a call whose target may not exist: `None` for a 404.
    async fn find<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        action: &'static str,
    ) -> Result<Option<T>> {
        let response = request.send().await.map_err(|error| {
            let reason = if error.is_timeout() {
                "request timed out"
            } else {
                "connection failed"
            };
            log::warn!(
                "hindsight request failed; bank={} action={action} reason={reason}",
                self.bank_id
            );
            failure(
                MemoryBackendFailure::Unavailable,
                format!("Hindsight {action} failed: {reason}"),
            )
        })?;
        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        if !status.is_success() {
            return Err(self.status_error(status, action).into());
        }

        response.json::<T>().await.map(Some).map_err(|_| {
            failure(
                MemoryBackendFailure::Rejected,
                format!("Hindsight {action} returned an unexpected payload"),
            )
            .into()
        })
    }

    fn status_error(&self, status: StatusCode, action: &'static str) -> MemoryBackendError {
        log::warn!(
            "hindsight returned error status; bank={} action={action} status={}",
            self.bank_id,
            status.as_u16()
        );
        let kind = if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
            MemoryBackendFailure::Unavailable
        } else {
            MemoryBackendFailure::Rejected
        };
        failure(
            kind,
            format!("Hindsight {action} failed (HTTP {})", status.as_u16()),
        )
    }
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Valid => "valid",
        State::Invalidated => "invalidated",
    }
}

pub(super) fn failure(
    failure: MemoryBackendFailure,
    message: impl Into<String>,
) -> MemoryBackendError {
    MemoryBackendError {
        backend: MemoryBackendKind::Hindsight,
        failure,
        message: message.into(),
    }
}
