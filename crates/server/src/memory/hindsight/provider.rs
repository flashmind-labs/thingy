//! The Hindsight memory provider.
//!
//! - Each user has one bank. The operator runs the server; it is not exposed to users.
//! - A saved or copied memory is one document with its text unchanged, and an id made from its
//!   scope and text, so writing it again never makes a second copy.
//! - A chat turn is one document whose facts Hindsight extracts itself.
//! - A change writes a new document that names the one it replaces, and archives that one.
//! - A fact learned from a chat can only be archived; it goes with its chat or account.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, SecondsFormat, TimeDelta, Utc};
use chrono_tz::Tz;
use futures::{StreamExt, TryStreamExt, stream};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    cached::Cached,
    config::HindsightServerConfig,
    memory::{
        memories::embeddings::EmbeddingModel,
        memories::{Hit, PROFILE_HEADER, Remembered, clip, did::redact, hit, speaks_language},
        provider::{
            MemoryBackendFailure, MemoryCapabilities, MemoryProvider, PrefetchQuery, TurnSync,
            TurnSyncRole, is_trivial_prompt, match_key,
        },
    },
    protocol::{MemoryBackendKind, MemorySource, RecallSensitivity},
    store::{
        Fact, MemoryKind, MemoryRow, Origin, Scope, Scored, Superseded, UNFILED, Validity,
        time_text,
    },
};

use super::client::{HindsightClient, RetainItem, State, Unit, VERBATIM, failure};

const MAX_FACT_CHARS: usize = 4_000;
/// Hindsight refuses a query past its token limit.
const MAX_QUERY_CHARS: usize = 1_500;
const MAX_QUESTION_CHARS: usize = 1_000;
const MAX_PROFILE_CHARS: usize = 1_500;
const MAX_TURN_CHARS: usize = 100_000;
/// Most earlier versions read for one memory.
const MAX_VERSIONS: usize = 20;
const BATCH: usize = 100;
const CONCURRENCY: usize = 8;
const LANGUAGE_CACHE_TTL: Duration = Duration::from_secs(300);
/// Starts the archive reason of a memory that a newer version replaced.
const REPLACED: &str = "replaced";
/// The archive reason of a forgotten chat fact, which no history may show.
const FORGOTTEN: &str = "forgotten";
/// Starts the id of a saved or copied memory's document.
const SAVED_PREFIX: &str = "m-";

/// The bank of one account.
pub fn bank_id_for(user_id: &str) -> String {
    let digest = hex::encode(Sha256::digest(user_id.as_bytes()));
    format!("thingy-{}", &digest[..32])
}

pub struct HindsightMemoryProvider {
    client: HindsightClient,
    default_model: &'static EmbeddingModel,
    bank_ready: AtomicBool,
    profile_ready: AtomicBool,
    cached_languages: Cached<Option<String>>,
}

impl HindsightMemoryProvider {
    pub fn new(
        server: &HindsightServerConfig,
        user_id: &str,
        default_model: &'static EmbeddingModel,
    ) -> Result<Self> {
        Ok(Self {
            client: HindsightClient::new(server, bank_id_for(user_id))?,
            default_model,
            bank_ready: AtomicBool::new(false),
            profile_ready: AtomicBool::new(false),
            cached_languages: Cached::default(),
        })
    }

    /// Checks the server is reachable and prepares the bank before the backend is activated.
    pub async fn verify_connection(&self) -> Result<()> {
        self.ensure_ready().await
    }

    async fn ensure_ready(&self) -> Result<()> {
        if !self.bank_ready.load(Ordering::Acquire) {
            self.client.ensure_bank().await?;
            self.bank_ready.store(true, Ordering::Release);
        }

        Ok(())
    }

    /// Creates the profile model after the first write. A failure costs only the profile.
    async fn keep_profile(&self) {
        if self.profile_ready.load(Ordering::Acquire) {
            return;
        }

        match self.client.ensure_profile().await {
            Ok(()) => self.profile_ready.store(true, Ordering::Release),
            Err(error) => log::warn!("unable to create the Hindsight user profile: {error:#}"),
        }
    }

    /// After a removal. A failure leaves the profile to its scheduled refresh.
    async fn refresh_profile(&self) {
        self.cached_languages.clear();

        if let Err(error) = self.client.refresh_profile().await {
            log::warn!("unable to refresh the Hindsight user profile: {error:#}");
        }
    }

    async fn delete_bank(&self) -> Result<()> {
        self.client.delete_bank().await?;
        self.bank_ready.store(false, Ordering::Release);
        self.profile_ready.store(false, Ordering::Release);
        self.cached_languages.clear();
        Ok(())
    }

    /// The unit of the memory `id` in `state`.
    async fn unit(&self, id: &str, state: State) -> Result<Option<Unit>> {
        if id.starts_with(SAVED_PREFIX) {
            if !valid_saved_id(id) {
                return Ok(None);
            }
            return self.client.document_unit(id, state).await;
        }

        let Ok(id) = id.parse::<Uuid>() else {
            return Ok(None);
        };
        let archived = matches!(state, State::Invalidated);
        Ok(self
            .client
            .unit(id)
            .await?
            .filter(|unit| unit.invalidated_at.is_some() == archived))
    }

    /// Writes saved memories unchanged and returns their ids, one per item and in order.
    async fn retain_saved(&self, items: Vec<RetainItem>) -> Result<Vec<String>> {
        let ids: Vec<String> = items.iter().map(|item| item.document_id.clone()).collect();
        let mut seen = HashSet::new();
        // Items of one request that share an id are merged into one document, so keep one.
        let items: Vec<RetainItem> = items
            .into_iter()
            .filter(|item| seen.insert(item.document_id.clone()))
            .collect();

        self.ensure_ready().await?;
        for batch in items.chunks(BATCH) {
            self.client.retain(batch).await?;
        }
        self.cached_languages.clear();
        self.keep_profile().await;
        Ok(ids)
    }

    /// Replaces the memory `id` with `fact`; what `fact` leaves out stays as it was.
    async fn change(
        &self,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(old) = self.unit(id, State::Valid).await? else {
            return Ok(None);
        };
        let previous = meta(&old, "previous").map(str::to_owned);
        let old_row = row(old.clone());
        let fact = Fact {
            category: fact
                .category
                .or_else(|| (old_row.category != UNFILED).then_some(old_row.category.as_str())),
            valid: fact.valid.or(Some(old_row.valid)),
            scope: fact.scope.or_else(|| Some(old_row.scope.clone())),
            kind: fact.kind.or(Some(old_row.kind)),
            at: fact.at.or(Some(old_row.at)),
            origin: fact.origin.or_else(|| old_row.origin.clone()),
            ..fact
        };
        let mut item = saved_item(&fact)?;
        let new_id = item.document_id.clone();
        let renamed = new_id != id;

        if let Some(previous) = if renamed {
            Some(id.to_owned())
        } else {
            previous
        } {
            item.metadata.insert("previous".to_owned(), previous);
        }

        self.retain_saved(vec![item]).await?;

        if renamed {
            let reason = match reason {
                Some(reason) => format!("{REPLACED}: {reason}"),
                None => REPLACED.to_owned(),
            };
            self.client.invalidate(&old.id, &reason).await?;
            self.refresh_profile().await;
        }

        Ok(Some(new_id))
    }

    /// Live rows matching `scope`, newest first.
    async fn rows(&self, scope: Option<&Scope>) -> Result<Vec<MemoryRow>> {
        let mut rows: Vec<MemoryRow> = self
            .client
            .units(State::Valid)
            .await?
            .into_iter()
            .map(row)
            .filter(|row| scope.is_none_or(|scope| row.scope == *scope))
            .collect();
        rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        Ok(rows)
    }
}

#[async_trait]
impl MemoryProvider for HindsightMemoryProvider {
    fn kind(&self) -> MemoryBackendKind {
        MemoryBackendKind::Hindsight
    }

    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities::HINDSIGHT
    }

    async fn prefetch(&self, query: &PrefetchQuery<'_>) -> Result<Vec<Scored>> {
        // Hindsight's scores are not calibrated, so sensitivity only sets how many are shown.
        let limit = match query.sensitivity {
            RecallSensitivity::Off => return Ok(Vec::new()),
            RecallSensitivity::Strict => 3,
            RecallSensitivity::Broad => 8,
            RecallSensitivity::Balanced | RecallSensitivity::Unknown => 5,
        };
        let message = query.message.trim();

        if message.is_empty() || (!query.has_prior_turns && is_trivial_prompt(message)) {
            return Ok(Vec::new());
        }

        let with_context = query.with_context.trim();
        let search = if with_context.is_empty() {
            message
        } else {
            with_context
        };
        let found = self
            .client
            .recall(&clip(search, MAX_QUERY_CHARS), None)
            .await?;

        Ok(found
            .into_iter()
            .map(row)
            .filter(|row| {
                !row.valid.ended(query.today)
                    && row.valid.from.is_none_or(|from| from <= query.today)
                    && !query.echoes(row)
            })
            .take(limit)
            .zip(0u8..)
            .map(|(row, rank)| Scored {
                row,
                score: 0.95 - f32::from(rank) * 0.015,
                model: self.default_model,
            })
            .collect())
    }

    async fn memory_profile(&self, _today: NaiveDate) -> Result<Option<String>> {
        let Some(content) = self.client.profile().await? else {
            return Ok(None);
        };
        let content = redact(content.trim());

        // With nothing to tell, Hindsight writes about what it did not find.
        if content.is_empty() || !self.client.has_facts().await? {
            return Ok(None);
        }

        Ok(Some(format!(
            "{PROFILE_HEADER}\n{}",
            clip(&content, MAX_PROFILE_CHARS)
        )))
    }

    async fn remembered_languages(&self, today: NaiveDate) -> Result<Option<String>> {
        let mut load_error = None;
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
                        hits.sort_by_key(|hit| Reverse(hit.at));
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

        match (cached, load_error) {
            (Some(found), _) => Ok(found),
            (None, Some(error)) => Err(error),
            (None, None) => Ok(None),
        }
    }

    async fn sync_turn(&self, turn: &TurnSync) -> Result<()> {
        let mut lines = Vec::new();
        let mut chars = 0;

        for message in &turn.messages {
            let text = redact(message.content.trim());
            if text.is_empty() {
                continue;
            }
            let role = match message.role {
                TurnSyncRole::User => "user",
                TurnSyncRole::Assistant => "assistant",
            };
            let text = clip(&text, MAX_TURN_CHARS.saturating_sub(chars));
            chars += text.chars().count();
            lines.push(json!({"role": role, "content": text}).to_string());
            if chars >= MAX_TURN_CHARS {
                break;
            }
        }

        let Some(first) = turn.messages.first() else {
            return Ok(());
        };

        if lines.is_empty() {
            return Ok(());
        }

        let chat = turn.chat.to_string();
        let item = RetainItem {
            content: lines.join("\n"),
            document_id: format!(
                "t-{}-{}",
                turn.chat.simple(),
                first.created_at.timestamp_millis()
            ),
            tags: vec!["scope:user".to_owned(), chat_tag(turn.chat)],
            metadata: BTreeMap::from([
                ("source".to_owned(), "learned".to_owned()),
                ("reference".to_owned(), chat),
            ]),
            timestamp: Some(timestamp(first.created_at)),
            strategy: None,
        };

        self.ensure_ready().await?;
        self.client.retain(&[item]).await?;
        self.cached_languages.clear();
        self.keep_profile().await;
        Ok(())
    }

    async fn store_fact(&self, fact: Fact<'_>) -> Result<String> {
        let item = saved_item(&fact)?;
        let id = item.document_id.clone();
        self.retain_saved(vec![item]).await?;
        Ok(id)
    }

    async fn store_facts_batch(&self, facts: Vec<Fact<'_>>) -> Result<Vec<String>> {
        let items = facts.iter().map(saved_item).collect::<Result<Vec<_>>>()?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
        self.retain_saved(items).await
    }

    async fn remember_fact(&self, fact: Fact<'_>) -> Result<Remembered> {
        let item = saved_item(&fact)?;
        let id = item.document_id.clone();
        let replaced = self.unit(&id, State::Valid).await?.is_some();

        if !replaced {
            self.retain_saved(vec![item]).await?;
        } else {
            self.change(&id, fact, None).await?;
        }

        Ok(Remembered { id, replaced })
    }

    async fn search(
        &self,
        query: &str,
        category: Option<&str>,
        scope: Option<&Scope>,
        limit: usize,
        include_ended: bool,
        today: NaiveDate,
    ) -> Result<Vec<Hit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let query = query.trim();
        let rows = if query.is_empty() {
            self.rows(scope).await?
        } else {
            let tag = scope.map(scope_tag);
            self.client
                .recall(&clip(query, MAX_QUERY_CHARS), tag.as_deref())
                .await?
                .into_iter()
                .map(row)
                .collect()
        };

        Ok(rows
            .into_iter()
            .filter(|row| category.is_none_or(|category| row.category == category))
            .filter(|row| include_ended || !row.valid.ended(today))
            .take(limit)
            .map(hit)
            .collect())
    }

    async fn list_rows(&self) -> Result<Vec<MemoryRow>> {
        self.rows(None).await
    }

    async fn memories_by_ids(&self, ids: &[String]) -> Result<Vec<MemoryRow>> {
        let lookups: Vec<_> = ids.iter().map(|id| self.unit(id, State::Valid)).collect();
        let units: Vec<Option<Unit>> = stream::iter(lookups)
            .buffered(CONCURRENCY)
            .try_collect()
            .await?;
        Ok(units.into_iter().flatten().map(row).collect())
    }

    async fn forget(&self, id: &str) -> Result<bool> {
        let live = self.unit(id, State::Valid).await?;

        if !id.starts_with(SAVED_PREFIX) {
            let Some(unit) = live else {
                return Ok(false);
            };
            self.client.invalidate(&unit.id, FORGOTTEN).await?;
            self.refresh_profile().await;
            return Ok(true);
        }

        let Some(unit) = (match live {
            Some(unit) => Some(unit),
            None => self.unit(id, State::Invalidated).await?,
        }) else {
            return Ok(false);
        };

        let mut previous = meta(&unit, "previous").map(str::to_owned);
        self.client.delete_document(id).await?;

        // The earlier versions go too, unless one of them was saved again and is live.
        let mut seen = HashSet::from([id.to_owned()]);
        while let Some(earlier) = previous.take() {
            if !earlier.starts_with(SAVED_PREFIX)
                || !seen.insert(earlier.clone())
                || self.unit(&earlier, State::Valid).await?.is_some()
            {
                break;
            }
            if let Some(unit) = self.unit(&earlier, State::Invalidated).await? {
                previous = meta(&unit, "previous").map(str::to_owned);
                self.client.delete_document(&earlier).await?;
            }
        }

        self.refresh_profile().await;
        Ok(true)
    }

    async fn forget_all(&self) -> Result<u64> {
        let count = self.client.units(State::Valid).await?.len();
        self.delete_bank().await?;
        Ok(u64::try_from(count).unwrap_or(u64::MAX))
    }

    async fn delete_account(&self) -> Result<()> {
        self.delete_bank().await
    }

    async fn forget_chat_sessions(&self, chats: &[Uuid]) -> Result<()> {
        for chat in chats {
            let tag = chat_tag(*chat);
            // Deleting shrinks the list, so the first page is read until it is empty.
            let mut deleted = HashSet::new();
            loop {
                let documents = self.client.documents_tagged(&tag).await?;
                let fresh: Vec<String> = documents
                    .into_iter()
                    .filter(|id| deleted.insert(id.clone()))
                    .collect();
                if fresh.is_empty() {
                    break;
                }
                for id in fresh {
                    self.client.delete_document(&id).await?;
                }
            }
        }

        self.refresh_profile().await;
        Ok(())
    }

    async fn edit_fact(&self, id: &str, content: &str, category: Option<&str>) -> Result<bool> {
        let fact = Fact {
            content,
            category,
            source: MemorySource::User {},
            valid: None,
            origin: None,
            scope: None,
            at: None,
            kind: None,
            refs: Vec::new(),
        };
        Ok(self.change(id, fact, None).await?.is_some())
    }

    async fn replace_fact(
        &self,
        id: &str,
        fact: Fact<'_>,
        reason: Option<&str>,
    ) -> Result<Option<String>> {
        self.change(id, fact, reason).await
    }

    async fn retract_fact(&self, id: &str, reason: &str) -> Result<bool> {
        let Some(unit) = self.unit(id, State::Valid).await? else {
            return Ok(false);
        };
        self.client.invalidate(&unit.id, reason).await?;
        self.refresh_profile().await;
        Ok(true)
    }

    async fn memories_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        zone: Tz,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        let first = from.with_timezone(&zone).date_naive();
        // `to` is exclusive.
        let last = (to - TimeDelta::seconds(1))
            .with_timezone(&zone)
            .date_naive();

        Ok(self
            .rows(None)
            .await?
            .into_iter()
            .filter(|row| {
                let happened = row.at >= from && row.at < to;
                let holds = row.valid != Validity::default()
                    && row.valid.from.is_none_or(|start| start <= last)
                    && row.valid.until.is_none_or(|end| end >= first);
                happened || holds
            })
            .take(limit)
            .map(hit)
            .collect())
    }

    async fn memory_history(&self, id: &str) -> Result<Vec<Superseded>> {
        let current = match self.unit(id, State::Valid).await? {
            Some(unit) => Some(unit),
            None => self.unit(id, State::Invalidated).await?,
        };
        let mut previous = current
            .as_ref()
            .and_then(|unit| meta(unit, "previous"))
            .map(str::to_owned);
        let mut seen = HashSet::from([id.to_owned()]);
        let mut versions = Vec::new();

        while let Some(earlier) = previous.take() {
            if versions.len() == MAX_VERSIONS || !seen.insert(earlier.clone()) {
                break;
            }
            let Some(unit) = self
                .unit(&earlier, State::Invalidated)
                .await?
                .filter(|unit| unit.invalidation_reason.as_deref() != Some(FORGOTTEN))
            else {
                break;
            };
            previous = meta(&unit, "previous").map(str::to_owned);
            versions.push(superseded(unit, id.to_owned()));
        }

        Ok(versions)
    }

    async fn all_memory_history(&self) -> Result<Vec<Superseded>> {
        let (live, archived) = tokio::try_join!(
            self.client.units(State::Valid),
            self.client.units(State::Invalidated),
        )?;
        // Forgotten facts are never shown again.
        let archived: Vec<Unit> = archived
            .into_iter()
            .filter(|unit| unit.invalidation_reason.as_deref() != Some(FORGOTTEN))
            .collect();
        // Each replaced id, and the memory that replaced it.
        let successors: HashMap<String, String> = live
            .iter()
            .chain(&archived)
            .filter_map(|unit| {
                let previous = meta(unit, "previous")?.to_owned();
                Some((previous, row(unit.clone()).id))
            })
            .collect();
        let mut versions: Vec<Superseded> = archived
            .into_iter()
            .filter_map(|unit| {
                let replaced = unit
                    .invalidation_reason
                    .as_deref()
                    .is_some_and(|reason| reason.starts_with(REPLACED));
                let mut current = row(unit.clone()).id;

                // An older version of a memory that was forgotten goes with it.
                if replaced && !successors.contains_key(&current) {
                    return None;
                }

                let mut seen = HashSet::from([current.clone()]);
                while let Some(next) = successors.get(&current) {
                    if !seen.insert(next.clone()) {
                        break;
                    }
                    current = next.clone();
                }
                Some(superseded(unit, current))
            })
            .collect();
        versions.sort_by(|a, b| b.superseded_at.cmp(&a.superseded_at));
        Ok(versions)
    }

    async fn reflect(&self, question: &str) -> Result<String> {
        let question = question.trim();

        if question.is_empty() || question.chars().count() > MAX_QUESTION_CHARS {
            return Err(failure(
                MemoryBackendFailure::Rejected,
                format!("the question must be 1 to {MAX_QUESTION_CHARS} characters"),
            )
            .into());
        }

        let answer = self.client.reflect(question).await?;
        Ok(answer.map_or_else(
            || "There are no memories yet.".to_owned(),
            |answer| redact(&answer),
        ))
    }
}

/// A memory to be kept word for word.
fn saved_item(fact: &Fact<'_>) -> Result<RetainItem> {
    if !fact.refs.is_empty() {
        return Err(failure(
            MemoryBackendFailure::Rejected,
            "structured memory refs are not supported by Hindsight",
        )
        .into());
    }

    let content = redact(fact.content.trim());

    if content.is_empty() || content.chars().count() > MAX_FACT_CHARS {
        return Err(failure(
            MemoryBackendFailure::Rejected,
            format!("memory text must be 1 to {MAX_FACT_CHARS} characters"),
        )
        .into());
    }

    let scope = fact.scope.clone().unwrap_or_default();
    let valid = fact.valid.unwrap_or_default();
    let mut metadata = BTreeMap::from([(
        "source".to_owned(),
        Into::<&'static str>::into(fact.source).to_owned(),
    )]);
    let entries = [
        ("category", fact.category.map(str::to_owned)),
        ("kind", fact.kind.map(|kind| kind.as_ref().to_owned())),
        ("valid_from", valid.from.map(|date| date.to_string())),
        ("valid_until", valid.until.map(|date| date.to_string())),
        (
            "reference",
            fact.origin.as_ref().map(|origin| origin.reference.clone()),
        ),
        (
            "quote",
            fact.origin.as_ref().and_then(|origin| origin.quote.clone()),
        ),
    ];
    for (key, value) in entries {
        if let Some(value) = value {
            metadata.insert(key.to_owned(), value);
        }
    }

    Ok(RetainItem {
        document_id: document_id(&scope, &content),
        content,
        tags: vec![scope_tag(&scope)],
        metadata,
        timestamp: Some(timestamp(fact.at.unwrap_or_else(Utc::now))),
        strategy: Some(VERBATIM),
    })
}

/// The same scope and text give the same id.
fn document_id(scope: &Scope, content: &str) -> String {
    let key = format!("{}\n{}", scope_tag(scope), match_key(content));
    let digest = hex::encode(Sha256::digest(key.as_bytes()));
    format!("{SAVED_PREFIX}{}", &digest[..32])
}

/// Whether `id` has the shape [`document_id`] makes, so it is safe in a URL path.
fn valid_saved_id(id: &str) -> bool {
    id.strip_prefix(SAVED_PREFIX)
        .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn scope_tag(scope: &Scope) -> String {
    format!(
        "scope:{}",
        scope.stored().unwrap_or_else(|| "user".to_owned())
    )
}

fn chat_tag(chat: Uuid) -> String {
    format!("chat:{chat}")
}

fn timestamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_time(raw: Option<&str>) -> DateTime<Utc> {
    raw.and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map_or_else(Utc::now, |time| time.with_timezone(&Utc))
}

fn meta<'a>(unit: &'a Unit, key: &str) -> Option<&'a str> {
    unit.metadata.as_ref()?.get(key).map(String::as_str)
}

fn row(unit: Unit) -> MemoryRow {
    let scope = unit
        .tags
        .iter()
        .flatten()
        .find_map(|tag| tag.strip_prefix("scope:"));
    let scope = Scope::from(scope);
    let at = parse_time(unit.mentioned_at.as_deref());
    let date = |key| meta(&unit, key).and_then(|date| date.parse::<NaiveDate>().ok());
    let valid = Validity {
        from: date("valid_from"),
        until: date("valid_until"),
    };
    let source = meta(&unit, "source")
        .and_then(|source| source.parse().ok())
        .unwrap_or(MemorySource::Learned {});
    let origin = meta(&unit, "reference").map(|reference| Origin {
        reference: reference.to_owned(),
        quote: meta(&unit, "quote").map(str::to_owned),
    });
    let category = meta(&unit, "category").unwrap_or(UNFILED).to_owned();
    let kind = meta(&unit, "kind")
        .and_then(|kind| kind.parse::<MemoryKind>().ok())
        .unwrap_or_default();

    MemoryRow {
        id: unit
            .document_id
            .filter(|id| id.starts_with(SAVED_PREFIX))
            .unwrap_or(unit.id),
        content: unit.text,
        category,
        source,
        updated_at: time_text(at),
        valid,
        origin,
        core: false,
        scope,
        at,
        kind,
        merged_into: None,
        refs: Vec::new(),
    }
}

fn superseded(unit: Unit, superseded_by: String) -> Superseded {
    let superseded_at = time_text(parse_time(unit.invalidated_at.as_deref()));
    let reason = unit.invalidation_reason.clone().unwrap_or_default();
    let (forgotten, reason) = match reason.strip_prefix(REPLACED) {
        Some(rest) => (None, rest.strip_prefix(": ").map(str::to_owned)),
        None => (Some(reason), None),
    };

    Superseded {
        row: row(unit),
        superseded_at,
        forgotten,
        reason,
        superseded_by,
    }
}
