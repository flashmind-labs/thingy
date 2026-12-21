//! The metadata stored with a memory, and rows read from it.

use super::{
    super::{
        MemoryKind, MemoryRef, MemoryRow, Origin, UNFILED, Validity, format_date, parse_date,
        pg_text,
    },
    AT, CATEGORY, CORE, ENDED_KEPT_DAYS, KIND, MAX_QUOTE_CHARS, MERGED_INTO, ORIGIN, QUOTE, REFS,
    SCOPE, SOURCE, Scope, Scored, UPDATED, USER, VALID_FROM, VALID_UNTIL,
};
use crate::{
    account::user::UserKey, memory::memories::embeddings::EmbeddingModel, protocol::MemorySource,
};
use chrono::{DateTime, Days, NaiveDateTime, Utc};
use flashmind::memory::{MemoryRecord, MemorySearchResult};
use std::{borrow::Cow, collections::HashMap};

pub(super) const UPDATED_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub(super) fn now_text() -> String {
    time_text(Utc::now())
}

/// `UPDATED_FORMAT` text of `time`, which sorts like the time itself.
pub(crate) fn time_text(time: DateTime<Utc>) -> String {
    time.format(UPDATED_FORMAT).to_string()
}

pub(super) fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(text, UPDATED_FORMAT)
        .ok()
        .map(|time| time.and_utc())
}

impl MemoryRow {
    /// When it last changed, when the record says.
    pub(crate) fn changed_at(&self) -> Option<DateTime<Utc>> {
        parse_time(&self.updated_at)
    }
}

/// When the store may delete a memory: a while after its days are over, never for records and plans.
pub(super) fn expiry(valid: &Validity, kind: MemoryKind) -> Option<i64> {
    if !kind.expires() {
        return None;
    }

    let kept = valid
        .until?
        .checked_add_days(Days::new(ENDED_KEPT_DAYS + 1))?;
    Some(kept.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// The stored metadata of a memory.
pub(super) struct Meta<'a> {
    pub(super) user: &'a str,
    pub(super) category: &'a str,
    pub(super) source: MemorySource,
    pub(super) valid: Validity,
    pub(super) origin: Option<&'a Origin>,
    pub(super) core: bool,
    pub(super) updated: &'a str,
    pub(super) scope: &'a Scope,
    pub(super) at: DateTime<Utc>,
    pub(super) kind: MemoryKind,
    pub(super) merged_into: Option<&'a str>,
    pub(super) refs: &'a [MemoryRef],
}

impl<'a> Meta<'a> {
    /// The metadata of `row`, kept by `user` and last changed at `updated`.
    pub(super) fn of(user: &'a UserKey, row: &'a MemoryRow, updated: &'a str) -> Self {
        Self {
            user: user.as_ref(),
            category: &row.category,
            source: row.source,
            valid: row.valid,
            origin: row.origin.as_ref(),
            core: row.core,
            updated,
            scope: &row.scope,
            at: row.at,
            kind: row.kind,
            merged_into: row.merged_into.as_deref(),
            refs: &row.refs,
        }
    }

    pub(super) fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = vec![
            (USER, self.user.to_owned()),
            (CATEGORY, self.category.to_owned()),
            (SOURCE, self.source.as_ref().to_owned()),
            (UPDATED, self.updated.to_owned()),
            (AT, time_text(self.at)),
            (KIND, self.kind.as_ref().to_owned()),
        ];
        if let Some(from) = format_date(self.valid.from) {
            pairs.push((VALID_FROM, from));
        }
        if let Some(until) = format_date(self.valid.until) {
            pairs.push((VALID_UNTIL, until));
        }
        if self.core {
            pairs.push((CORE, "1".to_owned()));
        }
        if let Some(summary) = self.merged_into {
            pairs.push((MERGED_INTO, summary.to_owned()));
        }
        if let Some(scope) = self.scope.stored() {
            pairs.push((SCOPE, scope));
        }
        if let Some(origin) = self.origin {
            pairs.push((ORIGIN, origin.reference.clone()));
            if let Some(quote) = &origin.quote {
                pairs.push((QUOTE, quote.chars().take(MAX_QUOTE_CHARS).collect()));
            }
        }
        if !self.refs.is_empty()
            && let Ok(encoded) = serde_json::to_string(self.refs)
        {
            pairs.push((REFS, encoded));
        }

        for (_, value) in &mut pairs {
            if let Cow::Owned(kept) = pg_text(value) {
                *value = kept;
            }
        }

        pairs
    }
}

/// A record's metadata by key.
pub(super) fn meta_map(meta: &[(String, String)]) -> HashMap<&str, &str> {
    meta.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

pub(super) fn row_from(id: String, content: String, meta: &[(String, String)]) -> MemoryRow {
    let meta = meta_map(meta);
    let date = |key| parse_date(meta.get(key).copied());
    let updated_at = meta.get(UPDATED).unwrap_or(&"").to_string();
    // Memories older than `at` count from their last change.
    let at = meta
        .get(AT)
        .and_then(|at| parse_time(at))
        .or_else(|| parse_time(&updated_at))
        .unwrap_or(DateTime::UNIX_EPOCH);
    MemoryRow {
        id,
        content,
        category: meta.get(CATEGORY).unwrap_or(&UNFILED).to_string(),
        source: meta
            .get(SOURCE)
            .copied()
            .unwrap_or("user")
            .parse::<MemorySource>()
            .unwrap_or(MemorySource::Learned {}),
        updated_at,
        valid: Validity {
            from: date(VALID_FROM),
            until: date(VALID_UNTIL),
        },
        origin: meta.get(ORIGIN).map(|reference| Origin {
            reference: reference.to_string(),
            quote: meta.get(QUOTE).map(|quote| quote.to_string()),
        }),
        core: meta.get(CORE) == Some(&"1"),
        scope: Scope::from(meta.get(SCOPE).copied()),
        at,
        kind: meta
            .get(KIND)
            .and_then(|kind| kind.parse().ok())
            .unwrap_or_default(),
        merged_into: meta.get(MERGED_INTO).map(|id| id.to_string()),
        refs: meta
            .get(REFS)
            .and_then(|encoded| serde_json::from_str::<Vec<MemoryRef>>(encoded).ok())
            .unwrap_or_default(),
    }
}

impl From<MemoryRecord> for MemoryRow {
    fn from(record: MemoryRecord) -> Self {
        row_from(record.id, record.content, &record.meta)
    }
}

/// A search result scored in `model`; `None` for a result with no id.
pub(super) fn scored(result: MemorySearchResult, model: &'static EmbeddingModel) -> Option<Scored> {
    Some(Scored {
        row: row_from(result.id?, result.content, &result.meta),
        score: result.score,
        model,
    })
}

pub(super) fn owned_by(record: &MemoryRecord, user: &UserKey) -> bool {
    meta_map(&record.meta).get(USER) == Some(&user.as_ref())
}
