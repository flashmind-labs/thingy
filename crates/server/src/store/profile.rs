//! State and notes of the one-time profile pass, curated user profile entries, and people profiles.

use super::{Store, pg_text};
use crate::{
    account::user::UserKey,
    protocol::{PersonRelation, ProfileActivityEvent, ProfileSection, ProfileSource},
};
use anyhow::Result;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{Row, postgres::PgRow, types::Json};
use uuid::Uuid;

/// One structured entry in the user's profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEntryRow {
    pub id: Uuid,
    pub section: ProfileSection,
    pub text: String,
    pub detail: Option<String>,
    pub source: ProfileSource,
    pub memory_ids: Vec<String>,
    pub updated_at: DateTime<Utc>,
}

/// Values to create or update a user profile entry.
pub struct NewProfileEntry<'a> {
    pub id: Option<Uuid>,
    pub section: ProfileSection,
    pub text: &'a str,
    pub detail: Option<&'a str>,
    pub source: ProfileSource,
    pub memory_ids: &'a [String],
}

/// One curated or user-edited profile of a person in the user's life.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonProfileRow {
    pub id: Uuid,
    pub entity_id: Option<Uuid>,
    pub name: String,
    pub relation: String,
    pub summary: String,
    pub aliases: Vec<String>,
    pub facts: Vec<String>,
    pub relations: Vec<PersonRelation>,
    pub memory_ids: Vec<String>,
    pub source: ProfileSource,
    pub updated_at: DateTime<Utc>,
}

/// Values to create or update a person profile.
pub struct NewPersonProfile<'a> {
    pub id: Option<Uuid>,
    pub entity_id: Option<Uuid>,
    pub name: &'a str,
    pub relation: &'a str,
    pub summary: &'a str,
    pub aliases: &'a [String],
    pub facts: &'a [String],
    pub relations: &'a [PersonRelation],
    pub memory_ids: &'a [String],
    pub source: ProfileSource,
}

/// When the background profile curator last ran for a user and its recorded activity log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileCurationState {
    pub curated_at: Option<DateTime<Utc>>,
    pub memory_count: i32,
    pub observation_count: i32,
    /// Edits to memory relations since the last curation.
    pub relation_changes: i32,
    /// When curation last failed, `None` once one succeeds.
    pub failed_at: Option<DateTime<Utc>>,
    pub activity: Vec<ProfileActivityEvent>,
    pub summary: Option<String>,
}

fn entry_from(row: &PgRow) -> Result<ProfileEntryRow> {
    let section: String = row.try_get("section")?;
    let source: String = row.try_get("source")?;
    Ok(ProfileEntryRow {
        id: row.try_get("id")?,
        section: section.parse().unwrap_or(ProfileSection::Unknown),
        text: row.try_get("text")?,
        detail: row.try_get("detail")?,
        source: source.parse().unwrap_or(ProfileSource::Unknown),
        memory_ids: row.try_get("memory_ids")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn person_from(row: &PgRow) -> Result<PersonProfileRow> {
    let source: String = row.try_get("source")?;
    let Json(relations): Json<Vec<PersonRelation>> = row.try_get("relations")?;
    Ok(PersonProfileRow {
        id: row.try_get("id")?,
        entity_id: row.try_get("entity_id")?,
        name: row.try_get("name")?,
        relation: row.try_get("relation")?,
        summary: row.try_get("summary")?,
        aliases: row.try_get("aliases")?,
        facts: row.try_get("facts")?,
        relations,
        memory_ids: row.try_get("memory_ids")?,
        source: source.parse().unwrap_or(ProfileSource::Unknown),
        updated_at: row.try_get("updated_at")?,
    })
}

/// One thing the profile pass noticed about the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileNote {
    /// The day of the email or event it came from, when it has one.
    pub date: Option<NaiveDate>,
    pub text: String,
}

/// How far the read of one source got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileRead {
    /// Mail before this is still to read; `None` before the first year.
    pub read_before: Option<DateTime<Utc>>,
    pub finished: bool,
    /// When a read of it last started; `None` before the first.
    pub attempted_at: Option<DateTime<Utc>>,
}

/// A saved note that is not condensed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNote {
    pub id: i64,
    pub note: ProfileNote,
}

impl Store {
    pub(crate) async fn profile_read(&self, user: &UserKey, source: &str) -> Result<ProfileRead> {
        let row = sqlx::query(
            "SELECT read_before, finished_at, attempted_at FROM profile_reads
             WHERE user_id=$1 AND source=$2",
        )
        .bind(user.as_ref())
        .bind(source)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(ProfileRead::default());
        };
        let finished: Option<DateTime<Utc>> = row.try_get("finished_at")?;
        Ok(ProfileRead {
            read_before: row.try_get("read_before")?,
            finished: finished.is_some(),
            attempted_at: row.try_get("attempted_at")?,
        })
    }

    /// Saves `notes` and moves the read of `source` back to `read_before`, together.
    pub(crate) async fn add_profile_notes(
        &self,
        user: &UserKey,
        source: &str,
        notes: &[ProfileNote],
        read_before: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let dates: Vec<Option<NaiveDate>> = notes.iter().map(|note| note.date).collect();
        let texts: Vec<&str> = notes.iter().map(|note| note.text.as_str()).collect();
        sqlx::query(
            "INSERT INTO profile_notes (user_id, source, noted_on, note)
             SELECT $1, $2, * FROM UNNEST($3::date[], $4::text[])",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(&dates)
        .bind(&texts)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, read_before) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, source) DO UPDATE SET read_before=excluded.read_before",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(read_before)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Notes that a read of `source` starts now.
    pub(crate) async fn start_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, attempted_at) VALUES ($1, $2, now())
             ON CONFLICT (user_id, source) DO UPDATE SET attempted_at=now()",
        )
        .bind(user.as_ref())
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn finish_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO profile_reads (user_id, source, finished_at) VALUES ($1, $2, now())
             ON CONFLICT (user_id, source) DO UPDATE SET finished_at=now()",
        )
        .bind(user.as_ref())
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets the read of `source` and its notes, so the next read starts over.
    pub(crate) async fn reset_profile_read(&self, user: &UserKey, source: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;

        for table in ["profile_notes", "profile_reads"] {
            sqlx::query(&format!(
                "DELETE FROM {table} WHERE user_id=$1 AND source=$2"
            ))
            .bind(user.as_ref())
            .bind(source)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// The notes about the user not condensed yet, undated ones first, then oldest first.
    pub(crate) async fn profile_notes(&self, user: &UserKey) -> Result<Vec<StoredNote>> {
        let rows = sqlx::query(
            "SELECT id, noted_on, note FROM profile_notes
             WHERE user_id=$1 AND condensed_at IS NULL
             ORDER BY noted_on NULLS FIRST, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(StoredNote {
                    id: row.try_get("id")?,
                    note: ProfileNote {
                        date: row.try_get("noted_on")?,
                        text: row.try_get("note")?,
                    },
                })
            })
            .collect()
    }

    /// Marks the notes `ids` condensed, so the next condensing leaves them out.
    pub(crate) async fn condensed_profile_notes(&self, user: &UserKey, ids: &[i64]) -> Result<()> {
        sqlx::query(
            "UPDATE profile_notes SET condensed_at=now() WHERE user_id=$1 AND id = ANY($2)",
        )
        .bind(user.as_ref())
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn list_profile_entries(
        &self,
        user: &UserKey,
    ) -> Result<Vec<ProfileEntryRow>> {
        let rows = sqlx::query(
            "SELECT id, section, text, detail, source, memory_ids, updated_at
             FROM user_profile_entries
             WHERE user_id=$1
             ORDER BY updated_at DESC, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(entry_from).collect()
    }

    pub(crate) async fn get_profile_entry(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<ProfileEntryRow>> {
        let row = sqlx::query(
            "SELECT id, section, text, detail, source, memory_ids, updated_at
             FROM user_profile_entries
             WHERE user_id=$1 AND id=$2",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(entry_from).transpose()
    }

    pub(crate) async fn upsert_profile_entry(
        &self,
        user: &UserKey,
        entry: NewProfileEntry<'_>,
    ) -> Result<ProfileEntryRow> {
        let text = pg_text(entry.text);
        let detail = entry.detail.map(pg_text);

        if let Some(id) = entry.id {
            let row = sqlx::query(
                "UPDATE user_profile_entries
                 SET section=$3, text=$4, detail=$5, source=$6, memory_ids=$7, updated_at=now()
                 WHERE user_id=$1 AND id=$2
                 RETURNING id, section, text, detail, source, memory_ids, updated_at",
            )
            .bind(user.as_ref())
            .bind(id)
            .bind(entry.section.as_ref())
            .bind(text.as_ref())
            .bind(detail.as_deref())
            .bind(entry.source.as_ref())
            .bind(entry.memory_ids)
            .fetch_optional(&self.pool)
            .await?;

            if let Some(row) = row {
                return entry_from(&row);
            }
        }

        let row = sqlx::query(
            "INSERT INTO user_profile_entries (user_id, section, text, detail, source, memory_ids)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, section, text, detail, source, memory_ids, updated_at",
        )
        .bind(user.as_ref())
        .bind(entry.section.as_ref())
        .bind(text.as_ref())
        .bind(detail.as_deref())
        .bind(entry.source.as_ref())
        .bind(entry.memory_ids)
        .fetch_one(&self.pool)
        .await?;
        entry_from(&row)
    }

    pub(crate) async fn delete_profile_entry(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<ProfileEntryRow>> {
        let row = sqlx::query(
            "DELETE FROM user_profile_entries
             WHERE user_id=$1 AND id=$2
             RETURNING id, section, text, detail, source, memory_ids, updated_at",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(entry_from).transpose()
    }

    pub(crate) async fn list_person_profiles(
        &self,
        user: &UserKey,
    ) -> Result<Vec<PersonProfileRow>> {
        let rows = sqlx::query(
            "SELECT id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at
             FROM person_profiles
             WHERE user_id=$1
             ORDER BY updated_at DESC, id",
        )
        .bind(user.as_ref())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(person_from).collect()
    }

    pub(crate) async fn get_person_profile(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<PersonProfileRow>> {
        let row = sqlx::query(
            "SELECT id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at
             FROM person_profiles
             WHERE user_id=$1 AND id=$2",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(person_from).transpose()
    }

    pub(crate) async fn person_profile_by_entity(
        &self,
        user: &UserKey,
        entity_id: Uuid,
    ) -> Result<Option<PersonProfileRow>> {
        let row = sqlx::query(
            "SELECT id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at
             FROM person_profiles
             WHERE user_id=$1 AND entity_id=$2",
        )
        .bind(user.as_ref())
        .bind(entity_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(person_from).transpose()
    }

    pub(crate) async fn upsert_person_profile(
        &self,
        user: &UserKey,
        person: NewPersonProfile<'_>,
    ) -> Result<PersonProfileRow> {
        let name = pg_text(person.name);
        let relation = pg_text(person.relation);
        let summary = pg_text(person.summary);
        let aliases: Vec<String> = person
            .aliases
            .iter()
            .map(|a| pg_text(a).into_owned())
            .collect();
        let facts: Vec<String> = person
            .facts
            .iter()
            .map(|f| pg_text(f).into_owned())
            .collect();

        if let Some(id) = person.id {
            let row = sqlx::query(
                "UPDATE person_profiles
                 SET entity_id=COALESCE($3, entity_id), name=$4, relation=$5, summary=$6,
                     aliases=$7, facts=$8, relations=$9, memory_ids=$10, source=$11, updated_at=now()
                 WHERE user_id=$1 AND id=$2
                 RETURNING id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at",
            )
            .bind(user.as_ref())
            .bind(id)
            .bind(person.entity_id)
            .bind(name.as_ref())
            .bind(relation.as_ref())
            .bind(summary.as_ref())
            .bind(&aliases)
            .bind(&facts)
            .bind(Json(person.relations))
            .bind(person.memory_ids)
            .bind(person.source.as_ref())
            .fetch_optional(&self.pool)
            .await?;

            if let Some(row) = row {
                return person_from(&row);
            }
        }

        if let Some(entity_id) = person.entity_id {
            let row = sqlx::query(
                "INSERT INTO person_profiles
                     (user_id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                 ON CONFLICT (user_id, entity_id) WHERE entity_id IS NOT NULL
                 DO UPDATE SET name=excluded.name, relation=excluded.relation, summary=excluded.summary,
                     aliases=excluded.aliases, facts=excluded.facts, relations=excluded.relations,
                     memory_ids=excluded.memory_ids, source=excluded.source, updated_at=now()
                 RETURNING id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at",
            )
            .bind(user.as_ref())
            .bind(entity_id)
            .bind(name.as_ref())
            .bind(relation.as_ref())
            .bind(summary.as_ref())
            .bind(&aliases)
            .bind(&facts)
            .bind(Json(person.relations))
            .bind(person.memory_ids)
            .bind(person.source.as_ref())
            .fetch_one(&self.pool)
            .await?;
            return person_from(&row);
        }

        let row = sqlx::query(
            "INSERT INTO person_profiles
                 (user_id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source)
             VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, $8, $9)
             RETURNING id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at",
        )
        .bind(user.as_ref())
        .bind(name.as_ref())
        .bind(relation.as_ref())
        .bind(summary.as_ref())
        .bind(&aliases)
        .bind(&facts)
        .bind(Json(person.relations))
        .bind(person.memory_ids)
        .bind(person.source.as_ref())
        .fetch_one(&self.pool)
        .await?;
        person_from(&row)
    }

    pub(crate) async fn delete_person_profile(
        &self,
        user: &UserKey,
        id: Uuid,
    ) -> Result<Option<PersonProfileRow>> {
        let row = sqlx::query(
            "DELETE FROM person_profiles
             WHERE user_id=$1 AND id=$2
             RETURNING id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at",
        )
        .bind(user.as_ref())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(person_from).transpose()
    }

    /// Rewrites references to a merged graph entity (`source` -> `target`) across `person_profiles`.
    pub(crate) async fn remap_person_entity(
        &self,
        user: &UserKey,
        source: Uuid,
        target: Uuid,
    ) -> Result<usize> {
        if source == target {
            return Ok(0);
        }

        let mut tx = self.pool.begin().await?;
        let mut touched = 0usize;

        let target_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM person_profiles WHERE user_id=$1 AND entity_id=$2)",
        )
        .bind(user.as_ref())
        .bind(target)
        .fetch_one(&mut *tx)
        .await?;

        let new_entity = if target_exists { None } else { Some(target) };
        let primary = sqlx::query(
            "UPDATE person_profiles
             SET entity_id=$3, updated_at=now()
             WHERE user_id=$1 AND entity_id=$2",
        )
        .bind(user.as_ref())
        .bind(source)
        .bind(new_entity)
        .execute(&mut *tx)
        .await?;
        touched += usize::try_from(primary.rows_affected()).unwrap_or(0);

        let rows = sqlx::query(
            "SELECT id, entity_id, name, relation, summary, aliases, facts, relations, memory_ids, source, updated_at
             FROM person_profiles
             WHERE user_id=$1
             FOR UPDATE",
        )
        .bind(user.as_ref())
        .fetch_all(&mut *tx)
        .await?;

        for row in &rows {
            let mut person = person_from(row)?;
            let mut changed = false;

            for rel in &mut person.relations {
                if rel.target_entity_id == Some(source) {
                    rel.target_entity_id = Some(target);
                    changed = true;
                }
            }

            if changed {
                sqlx::query(
                    "UPDATE person_profiles
                     SET relations=$3, updated_at=now()
                     WHERE user_id=$1 AND id=$2",
                )
                .bind(user.as_ref())
                .bind(person.id)
                .bind(Json(&person.relations))
                .execute(&mut *tx)
                .await?;
                touched += 1;
            }
        }

        tx.commit().await?;
        Ok(touched)
    }

    pub(crate) async fn profile_curation_state(
        &self,
        user: &UserKey,
    ) -> Result<ProfileCurationState> {
        let row = sqlx::query(
            "SELECT curated_at, memory_count, observation_count, relation_changes, failed_at,
                 activity, summary
             FROM profile_curation
             WHERE user_id=$1",
        )
        .bind(user.as_ref())
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(ProfileCurationState::default());
        };
        let Json(activity): Json<Vec<ProfileActivityEvent>> = row.try_get("activity")?;
        let raw_summary: String = row.try_get("summary")?;
        let summary = (!raw_summary.trim().is_empty()).then_some(raw_summary);
        Ok(ProfileCurationState {
            curated_at: row.try_get("curated_at")?,
            memory_count: row.try_get("memory_count")?,
            observation_count: row.try_get("observation_count")?,
            relation_changes: row.try_get("relation_changes")?,
            failed_at: row.try_get("failed_at")?,
            activity,
            summary,
        })
    }

    /// Counts an edit to relations, which may keep their number, toward the next curation.
    pub(crate) async fn stale_profile_curation(&self, user: &UserKey) -> Result<()> {
        sqlx::query("UPDATE profile_curation SET relation_changes = relation_changes + 1 WHERE user_id = $1")
            .bind(user.as_ref())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub(crate) async fn mark_profile_curated(
        &self,
        user: &UserKey,
        memory_count: i32,
        observation_count: i32,
        activity: &[ProfileActivityEvent],
        summary: Option<&str>,
    ) -> Result<()> {
        let summary = summary.map(pg_text).unwrap_or_default();
        sqlx::query(
            "INSERT INTO profile_curation (user_id, curated_at, memory_count, observation_count, activity, summary)
             VALUES ($1, now(), $2, $3, $4, $5)
             ON CONFLICT (user_id) DO UPDATE
             SET curated_at=now(),
                 memory_count=excluded.memory_count,
                 observation_count=excluded.observation_count,
                 relation_changes=0,
                 failed_at=NULL,
                 activity=excluded.activity,
                 summary=excluded.summary",
        )
        .bind(user.as_ref())
        .bind(memory_count)
        .bind(observation_count)
        .bind(Json(activity))
        .bind(summary.as_ref())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a failed organizer run with its activity log and summary; `curated_at` stays.
    pub(crate) async fn profile_curation_failed(
        &self,
        user: &UserKey,
        activity: &[ProfileActivityEvent],
        summary: Option<&str>,
    ) -> Result<()> {
        let summary = summary.map(pg_text).unwrap_or_default();
        sqlx::query(
            "INSERT INTO profile_curation (user_id, activity, summary, failed_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (user_id) DO UPDATE
             SET failed_at=now(),
                 activity=excluded.activity,
                 summary=excluded.summary",
        )
        .bind(user.as_ref())
        .bind(Json(activity))
        .bind(summary.as_ref())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/store_profile.rs"]
mod tests;
