//! HTTP client for the Honcho v3.10 REST API.
//!
//! Uses `Authorization: Bearer <key>`, enforces the configured per-request timeout,
//! and never logs API keys, headers, or memory contents.

use std::{net::IpAddr, sync::Arc, time::Duration};

use anyhow::Result;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url, redirect::Policy};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Host;

use crate::{
    account::credentials::net::{PublicOnly, is_public},
    memory::provider::{MemoryBackendError, MemoryBackendFailure},
};

use super::types::{
    ConclusionBatchCreateRequest, ConclusionQueryRequest, ConclusionResponse, HonchoConfig,
    ListFilterRequest, MessageBatchCreateRequest, PageResponse, PeerCardSetRequest,
    PeerContextResponse, PeerCreateRequest, PeerResponse, SessionCreateRequest, SessionResponse,
    WorkspaceCreateRequest, WorkspaceResponse, validate_path_segment,
};

/// Client bound to one user's Honcho workspace and bearer key.
#[derive(Clone)]
pub struct HonchoClient {
    http: Client,
    base_url: String,
    workspace_id: String,
    api_key: SecretString,
}

impl HonchoClient {
    pub fn new(config: &HonchoConfig) -> Result<Self> {
        if config.public_only {
            let parsed = Url::parse(&config.base_url)
                .map_err(|_| MemoryBackendError::honcho("invalid Honcho base URL"))?;
            if parsed.scheme() != "https" {
                return Err(MemoryBackendError::honcho(
                    "custom Honcho base URL on a shared server must use https://",
                )
                .into());
            }
            match parsed.host() {
                Some(Host::Ipv4(ip)) if !is_public(IpAddr::V4(ip)) => {
                    return Err(MemoryBackendError::honcho(
                        "custom Honcho base URL must point to a public internet address",
                    )
                    .into());
                }
                Some(Host::Ipv6(ip)) if !is_public(IpAddr::V6(ip)) => {
                    return Err(MemoryBackendError::honcho(
                        "custom Honcho base URL must point to a public internet address",
                    )
                    .into());
                }
                None => {
                    return Err(
                        MemoryBackendError::honcho("Honcho base URL must include a host").into(),
                    );
                }
                _ => {}
            }
        }

        let timeout = Duration::from_millis(u64::from(config.timeout_ms));
        let mut builder = thingy_proto::https::client()
            .redirect(Policy::none())
            .timeout(timeout)
            .connect_timeout(timeout);
        if config.public_only {
            builder = builder.dns_resolver(Arc::new(PublicOnly));
        }

        let http = builder.build().map_err(|error| {
            MemoryBackendError::honcho(format!("failed to build Honcho HTTP client: {error}"))
        })?;

        Ok(Self {
            http,
            base_url: config.base_url.trim_end_matches('/').to_owned(),
            workspace_id: config.workspace_id.clone(),
            api_key: config.api_key.clone(),
        })
    }

    pub fn workspace_id(&self) -> &str {
        &self.workspace_id
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("{}{path}", self.base_url);
        self.http
            .request(method, url)
            .bearer_auth(self.api_key.expose_secret())
    }

    async fn send(&self, builder: RequestBuilder, action: &'static str) -> Result<Response> {
        builder.send().await.map_err(|error| {
            let reason = if error.is_timeout() {
                "request timed out"
            } else if error.is_connect() {
                "connection failed"
            } else {
                "transport error"
            };
            log::warn!(
                "honcho request failed; workspace={} action={action} reason={reason}",
                self.workspace_id
            );
            MemoryBackendError::honcho_unavailable(format!("Honcho {action} failed: {reason}"))
                .into()
        })
    }

    async fn expect_json<T: DeserializeOwned>(
        &self,
        response: Response,
        action: &'static str,
    ) -> Result<T> {
        let status = response.status();
        if !status.is_success() {
            return Err(self.status_error(status, action).into());
        }

        response.json::<T>().await.map_err(|_| {
            log::warn!(
                "honcho response decode failed; workspace={} action={action} status={}",
                self.workspace_id,
                status.as_u16()
            );
            MemoryBackendError::honcho(format!("Honcho {action} returned an unexpected payload"))
                .into()
        })
    }

    fn status_error(&self, status: StatusCode, action: &'static str) -> MemoryBackendError {
        log::warn!(
            "honcho returned error status; workspace={} action={action} status={}",
            self.workspace_id,
            status.as_u16()
        );
        let (failure, detail) = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => (
                MemoryBackendFailure::Credentials,
                "Honcho rejected the API key",
            ),
            StatusCode::NOT_FOUND => (
                MemoryBackendFailure::Rejected,
                "Honcho resource was not found",
            ),
            StatusCode::CONFLICT => (
                MemoryBackendFailure::Unavailable,
                "Honcho reported a conflicting workspace or session state",
            ),
            StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => (
                MemoryBackendFailure::Rejected,
                "Honcho rejected the request parameters",
            ),
            StatusCode::TOO_MANY_REQUESTS => (
                MemoryBackendFailure::Unavailable,
                "Honcho rate limit exceeded",
            ),
            _ if status.is_server_error() => (
                MemoryBackendFailure::Unavailable,
                "Honcho server returned an upstream error",
            ),
            _ => (
                MemoryBackendFailure::Rejected,
                "Honcho returned an unexpected HTTP status",
            ),
        };
        MemoryBackendError::honcho_with(
            failure,
            format!("{detail} (HTTP {} during {action})", status.as_u16()),
        )
    }

    /// Idempotently creates or retrieves the user's Honcho workspace (`POST /v3/workspaces`).
    pub async fn ensure_workspace(&self) -> Result<WorkspaceResponse> {
        let body = WorkspaceCreateRequest {
            id: &self.workspace_id,
        };
        let req = self.request(Method::POST, "/v3/workspaces").json(&body);
        let resp = self.send(req, "ensure workspace").await?;
        self.expect_json(resp, "ensure workspace").await
    }

    /// Deletes the user's Honcho workspace (`DELETE /v3/workspaces/{workspace_id}`).
    /// Treats `404` as already deleted.
    pub async fn delete_workspace(&self) -> Result<()> {
        let path = format!("/v3/workspaces/{}", self.workspace_id);
        let resp = self
            .send(self.request(Method::DELETE, &path), "delete workspace")
            .await?;
        let status = resp.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            return Ok(());
        }

        Err(self.status_error(status, "delete workspace").into())
    }

    /// Idempotently creates or retrieves a peer (`POST /v3/workspaces/{ws}/peers`).
    pub async fn ensure_peer(&self, peer_id: &str) -> Result<PeerResponse> {
        let peer_id = validate_path_segment(peer_id, "peer id")?;
        let path = format!("/v3/workspaces/{}/peers", self.workspace_id);
        let body = PeerCreateRequest { id: peer_id };
        let resp = self
            .send(self.request(Method::POST, &path).json(&body), "ensure peer")
            .await?;
        self.expect_json(resp, "ensure peer").await
    }

    /// Lists peers in the workspace using offset pagination (`POST /v3/workspaces/{ws}/peers/list`).
    /// Never passes `?cursor=`, keeping Honcho's `Page<T>` response shape (`items`, `total`, `page`, `size`, `pages`).
    /// Treats `404` as an empty workspace.
    pub async fn list_peers(&self, page: u32, size: u32) -> Result<PageResponse<PeerResponse>> {
        let path = format!("/v3/workspaces/{}/peers/list", self.workspace_id);
        let req = self
            .request(Method::POST, &path)
            .query(&[("page", page), ("size", size)]);
        let body = ListFilterRequest { filters: None };
        let resp = self.send(req.json(&body), "list peers").await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(PageResponse {
                items: Vec::new(),
                total: Some(0),
                page: Some(page),
                size: Some(size),
                pages: Some(0),
            });
        }

        self.expect_json(resp, "list peers").await
    }

    /// Replaces or clears a peer's card and erases its representation history
    /// (`PUT /v3/workspaces/{ws}/peers/{peer}/card`). Treats `404` as already empty.
    pub async fn clear_peer_card(&self, peer_id: &str) -> Result<()> {
        let peer_id = validate_path_segment(peer_id, "peer id")?;
        let path = format!("/v3/workspaces/{}/peers/{peer_id}/card", self.workspace_id);
        let body = PeerCardSetRequest { peer_card: &[] };
        let resp = self
            .send(
                self.request(Method::PUT, &path).json(&body),
                "clear peer card",
            )
            .await?;
        let status = resp.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            return Ok(());
        }

        Err(self.status_error(status, "clear peer card").into())
    }

    /// Fetches peer representation and peer card (`GET /v3/workspaces/{ws}/peers/{peer}/context`).
    /// Returns `Ok(None)` when the peer or workspace has no context yet (`404`).
    pub async fn peer_context(
        &self,
        peer_id: &str,
        max_conclusions: u32,
    ) -> Result<Option<PeerContextResponse>> {
        let peer_id = validate_path_segment(peer_id, "peer id")?;
        let path = format!(
            "/v3/workspaces/{}/peers/{peer_id}/context",
            self.workspace_id
        );
        let req = self.request(Method::GET, &path).query(&[
            ("include_most_frequent", "true"),
            ("max_conclusions", &max_conclusions.to_string()),
        ]);
        let resp = self.send(req, "read peer context").await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        self.expect_json(resp, "read peer context").await.map(Some)
    }

    /// Idempotently creates or retrieves a session (`POST /v3/workspaces/{ws}/sessions`).
    /// Returns `Ok(None)` on `404`, which Honcho returns when a soft-deleted (`is_active = false`)
    /// session still occupies `body.id` pending async hard deletion.
    pub async fn ensure_session_if_active(
        &self,
        body: &SessionCreateRequest<'_>,
    ) -> Result<Option<SessionResponse>> {
        validate_path_segment(body.id, "session id")?;
        let path = format!("/v3/workspaces/{}/sessions", self.workspace_id);
        let resp = self
            .send(
                self.request(Method::POST, &path).json(body),
                "ensure session",
            )
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        self.expect_json(resp, "ensure session").await.map(Some)
    }

    /// Lists sessions in the workspace using offset pagination (`POST /v3/workspaces/{ws}/sessions/list`).
    pub async fn list_sessions(
        &self,
        page: u32,
        size: u32,
    ) -> Result<PageResponse<SessionResponse>> {
        let path = format!("/v3/workspaces/{}/sessions/list", self.workspace_id);
        let req = self
            .request(Method::POST, &path)
            .query(&[("page", page), ("size", size)]);
        let body = ListFilterRequest { filters: None };
        let resp = self.send(req.json(&body), "list sessions").await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(PageResponse {
                items: Vec::new(),
                total: Some(0),
                page: Some(page),
                size: Some(size),
                pages: Some(0),
            });
        }

        self.expect_json(resp, "list sessions").await
    }

    /// Deletes a session (`DELETE /v3/workspaces/{ws}/sessions/{session_id}`).
    pub async fn delete_session(&self, session_id: &str) -> Result<()> {
        let session_id = validate_path_segment(session_id, "session id")?;
        let path = format!("/v3/workspaces/{}/sessions/{session_id}", self.workspace_id);
        let resp = self
            .send(self.request(Method::DELETE, &path), "delete session")
            .await?;
        let status = resp.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            return Ok(());
        }

        Err(self.status_error(status, "delete session").into())
    }

    /// Appends a batch of messages to a session (`POST /v3/workspaces/{ws}/sessions/{sid}/messages`).
    pub async fn create_messages(
        &self,
        session_id: &str,
        batch: &MessageBatchCreateRequest,
    ) -> Result<()> {
        let session_id = validate_path_segment(session_id, "session id")?;
        let path = format!(
            "/v3/workspaces/{}/sessions/{session_id}/messages",
            self.workspace_id
        );
        let resp = self
            .send(
                self.request(Method::POST, &path).json(batch),
                "upload session messages",
            )
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(self.status_error(status, "upload session messages").into());
        }

        Ok(())
    }

    /// Creates conclusions (`POST /v3/workspaces/{ws}/conclusions`).
    pub async fn create_conclusions(
        &self,
        batch: &ConclusionBatchCreateRequest<'_>,
    ) -> Result<Vec<ConclusionResponse>> {
        let path = format!("/v3/workspaces/{}/conclusions", self.workspace_id);
        let resp = self
            .send(
                self.request(Method::POST, &path).json(batch),
                "create conclusion",
            )
            .await?;
        self.expect_json(resp, "create conclusion").await
    }

    /// Queries conclusions semantically (`POST /v3/workspaces/{ws}/conclusions/query`).
    pub async fn query_conclusions(
        &self,
        query: &ConclusionQueryRequest<'_>,
    ) -> Result<Vec<ConclusionResponse>> {
        let path = format!("/v3/workspaces/{}/conclusions/query", self.workspace_id);
        let resp = self
            .send(
                self.request(Method::POST, &path).json(query),
                "query conclusions",
            )
            .await?;
        self.expect_json(resp, "query conclusions").await
    }

    /// Lists conclusions using offset pagination (`POST /v3/workspaces/{ws}/conclusions/list`).
    /// Never sends `?cursor=`, keeping Honcho's `Page<T>` response shape across multi-page scans.
    pub async fn list_conclusions(
        &self,
        page: u32,
        size: u32,
        reverse: bool,
        filters: Option<Value>,
    ) -> Result<PageResponse<ConclusionResponse>> {
        let path = format!("/v3/workspaces/{}/conclusions/list", self.workspace_id);
        let req = self.request(Method::POST, &path).query(&[
            ("page", page.to_string()),
            ("size", size.to_string()),
            ("reverse", reverse.to_string()),
        ]);
        let body = ListFilterRequest { filters };
        let resp = self.send(req.json(&body), "list conclusions").await?;
        self.expect_json(resp, "list conclusions").await
    }

    /// Fetches one conclusion by id (`GET /v3/workspaces/{ws}/conclusions/{id}`), or `None` on `404`.
    pub async fn get_conclusion(&self, id: &str) -> Result<Option<ConclusionResponse>> {
        let id = validate_path_segment(id, "conclusion id")?;
        let path = format!("/v3/workspaces/{}/conclusions/{id}", self.workspace_id);
        let resp = self
            .send(self.request(Method::GET, &path), "get conclusion")
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        self.expect_json(resp, "get conclusion").await.map(Some)
    }

    /// Deletes one conclusion (`DELETE /v3/workspaces/{ws}/conclusions/{id}`); returns `false` on `404`.
    pub async fn delete_conclusion(&self, id: &str) -> Result<bool> {
        let id = validate_path_segment(id, "conclusion id")?;
        let path = format!("/v3/workspaces/{}/conclusions/{id}", self.workspace_id);
        let resp = self
            .send(self.request(Method::DELETE, &path), "delete conclusion")
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        if !status.is_success() {
            return Err(self.status_error(status, "delete conclusion").into());
        }

        Ok(true)
    }
}
