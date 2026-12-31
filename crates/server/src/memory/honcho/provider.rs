//! Opt-in Honcho v3 memory provider implementation.
//!
//! Account and scope isolation invariants:
//! - Every Thingy user gets a dedicated Honcho workspace (`<prefix>-<sha256_32(user_id)>`) and
//!   authenticates with their own sealed Honcho API key from `user_integrations`.
//! - Every Thingy [`Scope`] maps bijectively to a self-observing Honcho peer (`user`,
//!   `machine-<endpoint>`, `project-<base64url>`, `account-<base64url>`), with
//!   `observer_id == observed_id == peer_id` (matching `hermes-plugin-honcho`).
//! - Semantic queries pass `filters: {"observer_id": peer_id, "observed_id": peer_id}` AND
//!   re-verify `conclusion.observed_id` locally before returning so an upstream filter mismatch
//!   can never leak across scopes.
//! - Operations Honcho v3 conclusions do not support (in-place update, version history,
//!   temporal validity bounds, structured refs, categories, entity graph, local embedding moves)
//!   fail explicitly with [`UnsupportedMemoryOperation`].

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use futures::{StreamExt, TryStreamExt, stream};
use serde_json::json;
use uuid::Uuid;

use crate::{
    cached::Cached,
    lock,
    memory::{
        memories::{
            Hit, PROFILE_HEADER, Remembered, clip, did::redact, embeddings::EmbeddingModel, hit,
            speaks_language,
        },
        provider::{
            MemoryBackendError, MemoryCapabilities, MemoryProvider, PrefetchQuery, TurnSync,
            TurnSyncRole, UnsupportedMemoryOperation, is_trivial_prompt,
        },
    },
    protocol::{MemoryBackendKind, MemorySource, RecallSensitivity},
    store::{Fact, MemoryKind, MemoryRow, Origin, Scope, Scored, UNFILED, Validity, time_text},
};

use super::{
    client::HonchoClient,
    types::{
        ASSISTANT_PEER_ID, ConclusionBatchCreateRequest, ConclusionCreateItem,
        ConclusionQueryRequest, ConclusionResponse, HONCHO_MAX_BATCH_ITEMS,
        HONCHO_MAX_MESSAGE_CHARS, HonchoConfig, MessageBatchCreateRequest, MessageCreateItem,
        SessionCreateRequest, SessionPeerConfigInput, USER_PEER_ID, chat_from_session_id,
        chunk_message_content, peer_id_for_scope, scope_from_peer_id, session_id_for_chat,
        session_id_for_chat_epoch, validate_path_segment,
    },
};

/// Maximum cached peer or session ids retained in memory per user instance.
const MAX_CACHED_IDS: usize = 256;
/// Maximum pages fetched when listing all conclusions or sessions in a workspace (`50,000` items).
const MAX_LIST_PAGES: u32 = 500;
/// Page size for paginated Honcho list calls.
const LIST_PAGE_SIZE: u32 = 100;
/// Maximum scope peers queried during an unscoped semantic `search`.
const MAX_UNSCOPED_SEARCH_PEERS: usize = 64;
/// Bounded concurrency for multi-peer queries or bulk conclusion deletions.
const HONCHO_CONCURRENCY: usize = 8;
/// Maximum characters kept for a Honcho-derived user profile block.
const MAX_HONCHO_PROFILE_CHARS: usize = 1_500;
/// Maximum characters allowed when storing a single memory fact.
const MAX_FACT_CHARS: usize = 4_000;
/// TTL for cached spoken-language recall so chat turns do not issue an extra `/conclusions/query` call.
const LANGUAGE_CACHE_TTL: Duration = Duration::from_secs(300);

/// Opt-in memory provider backed by the Honcho v3 REST API.
pub struct HonchoMemoryProvider {
    client: HonchoClient,
    save_messages: bool,
    max_cosine_distance: f64,
    default_model: &'static EmbeddingModel,
    workspace_ready: AtomicBool,
    session_epoch: AtomicU64,
    initialized_peers: Mutex<HashSet<String>>,
    initialized_sessions: Mutex<HashSet<String>>,
    cached_languages: Cached<Option<String>>,
}

impl HonchoMemoryProvider {
    pub fn new(config: &HonchoConfig, default_model: &'static EmbeddingModel) -> Result<Self> {
        Ok(Self {
            client: HonchoClient::new(config)?,
            save_messages: config.save_messages,
            max_cosine_distance: config.max_cosine_distance,
            default_model,
            workspace_ready: AtomicBool::new(false),
            session_epoch: AtomicU64::new(0),
            initialized_peers: Mutex::new(HashSet::new()),
            initialized_sessions: Mutex::new(HashSet::new()),
            cached_languages: Cached::default(),
        })
    }

    pub fn workspace_id(&self) -> &str {
        self.client.workspace_id()
    }

    /// Verifies live connectivity and credentials against Honcho before activating the backend.
    pub async fn verify_connection(&self) -> Result<()> {
        self.client.ensure_workspace().await?;
        self.workspace_ready.store(true, Ordering::Release);
        self.ensure_peer_cached(USER_PEER_ID).await?;
        self.ensure_peer_cached(ASSISTANT_PEER_ID).await?;
        Ok(())
    }

    async fn ensure_ready(&self) -> Result<()> {
        if !self.workspace_ready.load(Ordering::Acquire) {
            self.client.ensure_workspace().await?;
            self.workspace_ready.store(true, Ordering::Release);
        }

        Ok(())
    }

    async fn ensure_peer_cached(&self, peer_id: &str) -> Result<()> {
        self.ensure_ready().await?;
        if lock(&self.initialized_peers).contains(peer_id) {
            return Ok(());
        }

        self.client.ensure_peer(peer_id).await?;
        let mut guard = lock(&self.initialized_peers);
        if guard.len() >= MAX_CACHED_IDS {
            guard.clear();
        }
        guard.insert(peer_id.to_owned());
        Ok(())
    }

    async fn ensure_chat_session_for_turn(&self, chat: Uuid) -> Result<String> {
        self.ensure_peer_cached(USER_PEER_ID).await?;
        self.ensure_peer_cached(ASSISTANT_PEER_ID).await?;

        let epoch = self.session_epoch.load(Ordering::Acquire);
        let candidate = session_id_for_chat_epoch(chat, epoch);
        if lock(&self.initialized_sessions).contains(&candidate) {
            return Ok(candidate);
        }

        let session_peers = || {
            let mut peers = BTreeMap::new();
            peers.insert(
                USER_PEER_ID.to_owned(),
                SessionPeerConfigInput {
                    observe_me: Some(true),
                    observe_others: Some(false),
                },
            );
            peers.insert(
                ASSISTANT_PEER_ID.to_owned(),
                SessionPeerConfigInput {
                    observe_me: Some(false),
                    observe_others: Some(false),
                },
            );
            peers
        };

        let resolved_id = if self
            .client
            .ensure_session_if_active(&SessionCreateRequest {
                id: &candidate,
                peers: Some(session_peers()),
            })
            .await?
            .is_some()
        {
            candidate
        } else {
            // Soft-deleted (`is_active = false`) Honcho session still occupies `candidate` (e.g.
            // after a server restart or provider rebuild following `ClearMemories`): rotate epoch.
            let next_epoch = u64::try_from(Utc::now().timestamp_millis())
                .unwrap_or(1)
                .max(epoch.saturating_add(1));
            self.session_epoch.store(next_epoch, Ordering::Release);
            let rotated = session_id_for_chat_epoch(chat, next_epoch);
            let created = self
                .client
                .ensure_session_if_active(&SessionCreateRequest {
                    id: &rotated,
                    peers: Some(session_peers()),
                })
                .await?;
            if created.is_none() {
                return Err(MemoryBackendError::honcho(
                    "Honcho returned 404 when creating session",
                )
                .into());
            }
            rotated
        };

        let mut guard = lock(&self.initialized_sessions);
        if guard.len() >= MAX_CACHED_IDS {
            guard.clear();
        }
        guard.insert(resolved_id.clone());
        Ok(resolved_id)
    }

    fn reset_caches(&self) {
        self.workspace_ready.store(false, Ordering::Release);
        lock(&self.initialized_peers).clear();
        lock(&self.initialized_sessions).clear();
        self.cached_languages.clear();
    }

    async fn list_all_conclusions(&self) -> Result<Vec<ConclusionResponse>> {
        self.ensure_ready().await?;
        let mut all = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut complete = false;

        for page in 1..=MAX_LIST_PAGES {
            // Honcho orders `/conclusions/list` newest-first by default (`reverse = false`).
            let resp = self
                .client
                .list_conclusions(page, LIST_PAGE_SIZE, false, None)
                .await?;
            let count = resp.items.len();
            for item in resp.items {
                if seen_ids.insert(item.id.clone()) {
                    all.push(item);
                }
            }

            if count == 0
                || resp
                    .pages
                    .map_or(count < LIST_PAGE_SIZE as usize, |p| page >= p)
            {
                complete = true;
                break;
            }
        }

        if !complete {
            return Err(MemoryBackendError::honcho(format!(
                "Honcho workspace exceeds {} memories; result is incomplete",
                MAX_LIST_PAGES * LIST_PAGE_SIZE
            ))
            .into());
        }

        Ok(all)
    }

    async fn delete_all_sessions(&self) -> Result<()> {
        for _ in 0..MAX_LIST_PAGES {
            let resp = self.client.list_sessions(1, LIST_PAGE_SIZE).await?;
            if resp.items.is_empty() {
                return Ok(());
            }

            for session in &resp.items {
                self.client.delete_session(&session.id).await?;
            }

            if resp
                .pages
                .map_or(resp.items.len() < LIST_PAGE_SIZE as usize, |p| p <= 1)
            {
                return Ok(());
            }
        }

        let remaining = self.client.list_sessions(1, 1).await?;
        if !remaining.items.is_empty() {
            return Err(MemoryBackendError::honcho(
                "Honcho workspace still has active sessions after reaching the deletion limit",
            )
            .into());
        }

        Ok(())
    }

    async fn list_scope_peers(&self) -> Result<Vec<String>> {
        let mut peers = Vec::new();
        let mut seen = HashSet::new();

        for page in 1..=MAX_LIST_PAGES {
            let resp = self.client.list_peers(page, LIST_PAGE_SIZE).await?;
            let count = resp.items.len();
            for peer in resp.items {
                if scope_from_peer_id(&peer.id).is_some() && seen.insert(peer.id.clone()) {
                    if peers.len() >= MAX_UNSCOPED_SEARCH_PEERS {
                        return Err(MemoryBackendError::honcho(format!(
                            "Honcho workspace has more than {MAX_UNSCOPED_SEARCH_PEERS} scopes; specify a scope to narrow recall"
                        ))
                        .into());
                    }
                    peers.push(peer.id);
                }
            }

            if count == 0
                || resp
                    .pages
                    .map_or(count < LIST_PAGE_SIZE as usize, |p| page >= p)
            {
                break;
            }
        }

        peers.sort_by(|a, b| {
            let a_user = a == USER_PEER_ID;
            let b_user = b == USER_PEER_ID;
            b_user.cmp(&a_user).then_with(|| a.cmp(b))
        });
        Ok(peers)
    }

    /// Clears all conclusions, sessions and the user peer card in the live workspace without
    /// issuing an asynchronous `DELETE /workspaces/{ws}` (`202 Accepted`) that could delete
    /// memories written right after.
    async fn forget_all_inner(&self) -> Result<u64> {
        self.ensure_ready().await?;
        let mut deleted = 0u64;

        for _ in 0..MAX_LIST_PAGES {
            let resp = self
                .client
                .list_conclusions(1, LIST_PAGE_SIZE, false, None)
                .await?;
            if resp.items.is_empty() {
                break;
            }

            let ids: Vec<String> = resp.items.into_iter().map(|item| item.id).collect();
            let batch_results: Vec<bool> = stream::iter(ids)
                .map(|id| async move { self.client.delete_conclusion(&id).await })
                .buffer_unordered(HONCHO_CONCURRENCY)
                .try_collect()
                .await?;
            deleted += batch_results.into_iter().filter(|ok| *ok).count() as u64;
        }

        let remaining = self.client.list_conclusions(1, 1, false, None).await?;
        if !remaining.items.is_empty() {
            return Err(MemoryBackendError::honcho(
                "Honcho workspace still has conclusions after reaching the deletion limit",
            )
            .into());
        }

        self.delete_all_sessions().await?;
        self.client.clear_peer_card(USER_PEER_ID).await?;
        let next_epoch = u64::try_from(Utc::now().timestamp_millis())
            .unwrap_or(1)
            .max(self.session_epoch.load(Ordering::Relaxed).saturating_add(1));
        self.session_epoch.store(next_epoch, Ordering::Release);
        lock(&self.initialized_sessions).clear();
        self.cached_languages.clear();
        Ok(deleted)
    }
}

#[async_trait]
impl MemoryProvider for HonchoMemoryProvider {
    fn kind(&self) -> MemoryBackendKind {
        MemoryBackendKind::Honcho
    }

    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities::honcho(self.save_messages)
    }

    async fn prefetch(&self, query: &PrefetchQuery<'_>) -> Result<Vec<Scored>> {
        if query.sensitivity == RecallSensitivity::Off {
            return Ok(Vec::new());
        }

        let message = query.message.trim();
        if message.is_empty() {
            return Ok(Vec::new());
        }

        if !query.has_prior_turns && is_trivial_prompt(message) {
            return Ok(Vec::new());
        }

        self.ensure_peer_cached(USER_PEER_ID).await?;

        let (top_k, distance) = match query.sensitivity {
            RecallSensitivity::Strict => (4, (self.max_cosine_distance * 0.7).clamp(0.05, 1.0)),
            RecallSensitivity::Broad => (10, (self.max_cosine_distance * 1.25).clamp(0.05, 1.0)),
            RecallSensitivity::Balanced | RecallSensitivity::Unknown | RecallSensitivity::Off => {
                (8, self.max_cosine_distance)
            }
        };

        let raw_search = if !query.with_context.trim().is_empty() {
            query.with_context.trim()
        } else {
            message
        };
        let clipped = clip(raw_search, MAX_FACT_CHARS);
        let conclusions = self
            .client
            .query_conclusions(&ConclusionQueryRequest {
                query: &clipped,
                top_k,
                distance: Some(distance),
                filters: Some(json!({
                    "observer_id": USER_PEER_ID,
                    "observed_id": USER_PEER_ID,
                })),
            })
            .await?;

        let mut ranked = Vec::new();
        for (idx, item) in conclusions.into_iter().enumerate() {
            if item.observer_id != USER_PEER_ID || item.observed_id != USER_PEER_ID {
                continue;
            }
            let Some(row) = conclusion_to_row(item) else {
                continue;
            };
            if query.echoes(&row) {
                continue;
            }
            let step = (idx.min(20) as f32) * 0.015;
            let score = (0.95 - step).max(0.60);
            ranked.push(Scored {
                row,
                score,
                model: self.default_model,
            });
        }

        Ok(ranked)
    }

    async fn memory_profile(&self, _today: NaiveDate) -> Result<Option<String>> {
        self.ensure_peer_cached(USER_PEER_ID).await?;
        let Some(context) = self.client.peer_context(USER_PEER_ID, 15).await? else {
            return Ok(None);
        };

        let mut lines = Vec::new();
        if let Some(card) = context.peer_card {
            for item in card {
                let clean = redact(item.trim());
                if !clean.is_empty() {
                    lines.push(format!("- {clean}"));
                }
            }
        }
        if let Some(representation) = context.representation {
            let clean = redact(representation.trim());
            if !clean.is_empty() {
                lines.push(clean);
            }
        }

        if lines.is_empty() {
            return Ok(None);
        }

        let body = clip(&lines.join("\n"), MAX_HONCHO_PROFILE_CHARS);
        Ok(Some(format!("{PROFILE_HEADER}\n{body}")))
    }

    async fn remembered_languages(&self, today: NaiveDate) -> Result<Option<String>> {
        let mut load_error: Option<anyhow::Error> = None;
        let cached = self
            .cached_languages
            .get(LANGUAGE_CACHE_TTL, async {
                match self
                    .search(
                        "speaks language",
                        None,
                        Some(&Scope::User),
                        10,
                        false,
                        today,
                    )
                    .await
                {
                    Ok(mut hits) => {
                        hits.sort_by_key(|a| std::cmp::Reverse(a.at));
                        Some(
                            hits.into_iter()
                                .map(|hit| hit.content)
                                .find(|content| speaks_language(content)),
                        )
                    }
                    Err(error) => {
                        load_error = Some(error);
                        None
                    }
                }
            })
            .await;

        if let Some(found) = cached {
            return Ok(found);
        }

        match load_error {
            Some(error) => Err(error),
            None => Ok(None),
        }
    }

    async fn sync_turn(&self, turn: &TurnSync) -> Result<()> {
        if !self.save_messages || turn.messages.is_empty() {
            return Ok(());
        }

        let mut items = Vec::new();
        for message in &turn.messages {
            let redacted = redact(message.content.trim());
            if redacted.is_empty() {
                continue;
            }
            let peer_id = match message.role {
                TurnSyncRole::User => USER_PEER_ID,
                TurnSyncRole::Assistant => ASSISTANT_PEER_ID,
            };
            for chunk in chunk_message_content(&redacted, HONCHO_MAX_MESSAGE_CHARS) {
                items.push(MessageCreateItem {
                    content: chunk,
                    peer_id: peer_id.to_owned(),
                    created_at: Some(message.created_at),
                });
            }
        }

        if items.is_empty() {
            return Ok(());
        }

        let session_id = self.ensure_chat_session_for_turn(turn.chat).await?;

        for batch in items.chunks(HONCHO_MAX_BATCH_ITEMS) {
            self.client
                .create_messages(
                    &session_id,
                    &MessageBatchCreateRequest {
                        messages: batch.to_vec(),
                    },
                )
                .await?;
        }

        Ok(())
    }

    async fn store_fact(&self, fact: Fact<'_>) -> Result<String> {
        let mut ids = self.store_facts_batch(vec![fact]).await?;
        ids.pop().ok_or_else(|| {
            MemoryBackendError::honcho("Honcho returned an empty conclusion batch").into()
        })
    }

    async fn store_facts_batch(&self, facts: Vec<Fact<'_>>) -> Result<Vec<String>> {
        if facts.is_empty() {
            return Ok(Vec::new());
        }

        struct ValidatedFact {
            clean: String,
            observed_id: String,
            invalidates_languages: bool,
        }

        let mut validated = Vec::with_capacity(facts.len());
        let mut unique_peers = HashSet::new();

        for fact in facts {
            if fact
                .valid
                .is_some_and(|v| v.from.is_some() || v.until.is_some())
            {
                return Err(UnsupportedMemoryOperation {
                    backend: MemoryBackendKind::Honcho,
                    operation: "temporal validity bounds (valid_from and valid_until)",
                }
                .into());
            }

            if !fact.refs.is_empty() {
                return Err(UnsupportedMemoryOperation {
                    backend: MemoryBackendKind::Honcho,
                    operation: "structured memory refs",
                }
                .into());
            }

            if fact.category.is_some() {
                return Err(UnsupportedMemoryOperation {
                    backend: MemoryBackendKind::Honcho,
                    operation: "memory categories",
                }
                .into());
            }

            let clean = redact(fact.content.trim());
            if clean.is_empty() || clean.chars().count() > MAX_FACT_CHARS {
                return Err(MemoryBackendError::honcho(format!(
                    "memory text must be 1 to {MAX_FACT_CHARS} characters"
                ))
                .into());
            }

            let scope = fact.scope.unwrap_or(Scope::User);
            let observed_id = peer_id_for_scope(&scope)?;
            unique_peers.insert(observed_id.clone());

            let invalidates_languages = scope == Scope::User && speaks_language(&clean);
            validated.push(ValidatedFact {
                clean,
                observed_id,
                invalidates_languages,
            });
        }

        for peer_id in &unique_peers {
            self.ensure_peer_cached(peer_id).await?;
        }

        let mut ids = Vec::with_capacity(validated.len());
        let mut clear_langs = false;

        for chunk in validated.chunks(HONCHO_MAX_BATCH_ITEMS) {
            let items: Vec<ConclusionCreateItem<'_>> = chunk
                .iter()
                .map(|entry| {
                    if entry.invalidates_languages {
                        clear_langs = true;
                    }
                    // Explicit facts are stored as standalone peer conclusions (`session_id: None`),
                    // matching `hermes-plugin-honcho`, so deleting a chat session never wipes
                    // explicitly remembered facts.
                    ConclusionCreateItem {
                        content: &entry.clean,
                        observer_id: &entry.observed_id,
                        observed_id: &entry.observed_id,
                        session_id: None,
                    }
                })
                .collect();

            let created = self
                .client
                .create_conclusions(&ConclusionBatchCreateRequest { conclusions: items })
                .await?;
            if created.len() != chunk.len() {
                return Err(MemoryBackendError::honcho(
                    "Honcho returned a mismatched conclusion batch count",
                )
                .into());
            }
            ids.extend(created.into_iter().map(|c| c.id));
        }

        if clear_langs {
            self.cached_languages.clear();
        }

        Ok(ids)
    }

    async fn remember_fact(&self, fact: Fact<'_>) -> Result<Remembered> {
        let id = self.store_fact(fact).await?;
        Ok(Remembered {
            id,
            replaced: false,
        })
    }

    async fn search(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
        _include_ended: bool,
        _today: NaiveDate,
    ) -> Result<Vec<Hit>> {
        if category.is_some() {
            return Err(UnsupportedMemoryOperation {
                backend: MemoryBackendKind::Honcho,
                operation: "category filtering",
            }
            .into());
        }

        if limit == 0 {
            return Ok(Vec::new());
        }

        self.ensure_ready().await?;
        let expected_peer = scope.map(peer_id_for_scope).transpose()?;
        if let Some(peer_id) = &expected_peer {
            self.ensure_peer_cached(peer_id).await?;
        }
        let scoped_filters = expected_peer.as_ref().map(|peer_id| {
            json!({
                "observer_id": peer_id,
                "observed_id": peer_id,
            })
        });

        let trimmed = query.trim();
        let conclusions = if trimmed.is_empty() {
            let mut listed = Vec::with_capacity(limit.min(LIST_PAGE_SIZE as usize));
            let mut seen_ids = HashSet::new();
            for page in 1..=MAX_LIST_PAGES {
                let remaining = limit.saturating_sub(listed.len());
                if remaining == 0 {
                    break;
                }
                let size = if page == 1 && limit <= LIST_PAGE_SIZE as usize {
                    u32::try_from(limit.max(1)).unwrap_or(LIST_PAGE_SIZE)
                } else {
                    LIST_PAGE_SIZE
                };
                let resp = self
                    .client
                    .list_conclusions(page, size, false, scoped_filters.clone())
                    .await?;
                let count = resp.items.len();
                for item in resp.items {
                    if seen_ids.insert(item.id.clone()) {
                        listed.push(item);
                    }
                }
                let reached_end =
                    count == 0 || resp.pages.map_or(count < size as usize, |p| page >= p);
                if reached_end || listed.len() >= limit {
                    break;
                }
            }
            listed
        } else if let Some(filters) = scoped_filters {
            let top_k = limit.clamp(1, HONCHO_MAX_BATCH_ITEMS);
            self.client
                .query_conclusions(&ConclusionQueryRequest {
                    query: trimmed,
                    top_k,
                    distance: Some(self.max_cosine_distance),
                    filters: Some(filters),
                })
                .await?
        } else {
            let peers = self.list_scope_peers().await?;
            if peers.is_empty() {
                Vec::new()
            } else {
                let top_k = limit.clamp(1, HONCHO_MAX_BATCH_ITEMS);
                let mut per_peer: Vec<(usize, Vec<ConclusionResponse>)> =
                    stream::iter(peers.into_iter().enumerate())
                        .map(|(order, peer_id)| async move {
                            let items = self
                                .client
                                .query_conclusions(&ConclusionQueryRequest {
                                    query: trimmed,
                                    top_k,
                                    distance: Some(self.max_cosine_distance),
                                    filters: Some(json!({
                                        "observer_id": &peer_id,
                                        "observed_id": &peer_id,
                                    })),
                                })
                                .await?;
                            let filtered: Vec<ConclusionResponse> = items
                                .into_iter()
                                .filter(|item| {
                                    item.observer_id == peer_id && item.observed_id == peer_id
                                })
                                .collect();
                            Ok::<(usize, Vec<ConclusionResponse>), anyhow::Error>((order, filtered))
                        })
                        .buffer_unordered(HONCHO_CONCURRENCY)
                        .try_collect()
                        .await?;
                per_peer.sort_by_key(|(order, _)| *order);

                let max_len = per_peer.iter().map(|(_, b)| b.len()).max().unwrap_or(0);
                let mut interleaved = Vec::new();
                let mut seen_ids = HashSet::new();
                for rank in 0..max_len {
                    for (_, bucket) in &per_peer {
                        if let Some(item) = bucket.get(rank)
                            && seen_ids.insert(item.id.clone())
                        {
                            interleaved.push(item.clone());
                        }
                    }
                }
                interleaved
            }
        };

        Ok(conclusions
            .into_iter()
            .filter(|item| {
                expected_peer
                    .as_ref()
                    .is_none_or(|peer| &item.observer_id == peer && &item.observed_id == peer)
            })
            .filter_map(conclusion_to_row)
            .filter(|row| scope.is_none_or(|expected| &row.scope == expected))
            .take(limit)
            .map(hit)
            .collect())
    }

    async fn list_rows(&self) -> Result<Vec<MemoryRow>> {
        let items = self.list_all_conclusions().await?;
        Ok(items.into_iter().filter_map(conclusion_to_row).collect())
    }

    async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        self.ensure_ready().await?;
        let mut seen = HashSet::new();
        let mut valid_ids = Vec::with_capacity(ids.len());
        for raw in ids {
            if let Ok(clean) = validate_path_segment(raw, "conclusion id")
                && seen.insert(clean)
            {
                valid_ids.push(clean);
            }
        }
        if valid_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut rows = Vec::with_capacity(valid_ids.len());
        for chunk in valid_ids.chunks(LIST_PAGE_SIZE as usize) {
            let resp = self
                .client
                .list_conclusions(
                    1,
                    LIST_PAGE_SIZE,
                    false,
                    Some(json!({ "id": { "in": chunk } })),
                )
                .await?;
            for item in resp.items {
                if seen.contains(item.id.as_str())
                    && let Some(row) = conclusion_to_row(item)
                {
                    rows.push(row);
                }
            }
        }

        Ok(rows)
    }

    async fn forget(&self, id: &str) -> Result<bool> {
        self.ensure_ready().await?;
        let Some(existing) = self.client.get_conclusion(id).await? else {
            return Ok(false);
        };
        if scope_from_peer_id(&existing.observed_id).is_none() {
            return Ok(false);
        }

        let deleted = self.client.delete_conclusion(&existing.id).await?;
        if deleted && existing.observed_id == USER_PEER_ID && speaks_language(&existing.content) {
            self.cached_languages.clear();
        }
        Ok(deleted)
    }

    async fn forget_all(&self) -> Result<u64> {
        self.forget_all_inner().await
    }

    async fn delete_account(&self) -> Result<()> {
        let result = async {
            self.delete_all_sessions().await?;
            self.client.delete_workspace().await
        }
        .await;
        self.reset_caches();
        result
    }

    async fn forget_chat_sessions(&self, chats: &[Uuid]) -> Result<()> {
        if chats.is_empty() {
            return Ok(());
        }

        let target_chats: HashSet<Uuid> = chats.iter().copied().collect();
        let mut to_delete = BTreeSet::new();

        // Discover all active workspace sessions belonging to `chats`, including `-g<epoch>`
        // sessions created before a server restart or provider rebuild.
        for page in 1..=MAX_LIST_PAGES {
            let resp = self.client.list_sessions(page, LIST_PAGE_SIZE).await?;
            let count = resp.items.len();
            for session in resp.items {
                if chat_from_session_id(&session.id).is_some_and(|id| target_chats.contains(&id)) {
                    to_delete.insert(session.id);
                }
            }
            if count == 0
                || resp
                    .pages
                    .map_or(count < LIST_PAGE_SIZE as usize, |p| page >= p)
            {
                break;
            }
        }

        let epoch = self.session_epoch.load(Ordering::Acquire);
        for chat in chats {
            to_delete.insert(session_id_for_chat(*chat));
            if epoch > 0 {
                to_delete.insert(session_id_for_chat_epoch(*chat, epoch));
            }
        }

        for sid in &to_delete {
            self.client.delete_session(sid).await?;
            lock(&self.initialized_sessions).remove(sid);
        }

        self.cached_languages.clear();
        Ok(())
    }
}

fn conclusion_to_row(item: ConclusionResponse) -> Option<MemoryRow> {
    let scope = scope_from_peer_id(&item.observed_id)?;
    let at = parse_honcho_timestamp(&item.created_at);
    let source = if item.session_id.is_some() || item.observer_id == ASSISTANT_PEER_ID {
        MemorySource::Learned {}
    } else {
        MemorySource::User {}
    };
    let origin = item
        .session_id
        .as_deref()
        .and_then(chat_from_session_id)
        .map(|chat| Origin {
            reference: chat.to_string(),
            quote: None,
        });

    Some(MemoryRow {
        id: item.id,
        content: item.content,
        category: UNFILED.to_owned(),
        source,
        updated_at: time_text(at),
        valid: Validity::default(),
        origin,
        core: false,
        scope,
        at,
        kind: MemoryKind::Fact,
        merged_into: None,
        refs: Vec::new(),
    })
}

fn parse_honcho_timestamp(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}
