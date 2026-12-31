//! The user's structured profile and curated profiles of people in their life.

use super::User;
use crate::{
    memory::profile::{curator, view},
    protocol::{
        MemorySource, PersonProfile, ProfileEntry, ProfileSection, ProfileSource, UserProfile,
    },
    store::{
        Fact, NewPersonProfile, NewProfileEntry, PersonProfileRow, ProfileCurationState,
        ProfileEntryRow, Scope,
    },
};
use anyhow::Result;
use uuid::Uuid;

impl User {
    pub(crate) async fn list_profile_entries(&self) -> Result<Vec<ProfileEntryRow>> {
        self.store.list_profile_entries(&self.key).await
    }

    pub(crate) async fn get_profile_entry(&self, id: Uuid) -> Result<Option<ProfileEntryRow>> {
        self.store.get_profile_entry(&self.key, id).await
    }

    pub(crate) async fn upsert_profile_entry(
        &self,
        entry: NewProfileEntry<'_>,
    ) -> Result<ProfileEntryRow> {
        self.store.upsert_profile_entry(&self.key, entry).await
    }

    pub(crate) async fn delete_profile_entry(&self, id: Uuid) -> Result<Option<ProfileEntryRow>> {
        self.store.delete_profile_entry(&self.key, id).await
    }

    pub(crate) async fn list_person_profiles(&self) -> Result<Vec<PersonProfileRow>> {
        self.store.list_person_profiles(&self.key).await
    }

    pub(crate) async fn get_person_profile(&self, id: Uuid) -> Result<Option<PersonProfileRow>> {
        self.store.get_person_profile(&self.key, id).await
    }

    pub(crate) async fn person_profile_by_entity(
        &self,
        entity_id: Uuid,
    ) -> Result<Option<PersonProfileRow>> {
        self.store
            .person_profile_by_entity(&self.key, entity_id)
            .await
    }

    pub(crate) async fn upsert_person_profile(
        &self,
        person: NewPersonProfile<'_>,
    ) -> Result<PersonProfileRow> {
        self.store.upsert_person_profile(&self.key, person).await
    }

    pub(crate) async fn delete_person_profile(&self, id: Uuid) -> Result<Option<PersonProfileRow>> {
        self.store.delete_person_profile(&self.key, id).await
    }

    pub(crate) async fn remap_person_entity(&self, source: Uuid, target: Uuid) -> Result<usize> {
        self.store
            .remap_person_entity(&self.key, source, target)
            .await
    }

    pub(crate) async fn profile_curation_state(&self) -> Result<ProfileCurationState> {
        self.store.profile_curation_state(&self.key).await
    }

    pub(crate) async fn mark_profile_curated(
        &self,
        memory_count: i32,
        observation_count: i32,
        activity: &[crate::protocol::ProfileActivityEvent],
        summary: Option<&str>,
    ) -> Result<()> {
        self.store
            .mark_profile_curated(
                &self.key,
                memory_count,
                observation_count,
                activity,
                summary,
            )
            .await
    }

    pub(crate) async fn profile_curation_failed(
        &self,
        activity: &[crate::protocol::ProfileActivityEvent],
        summary: Option<&str>,
    ) -> Result<()> {
        self.store
            .profile_curation_failed(&self.key, activity, summary)
            .await
    }

    /// Assembles the live user profile from saved timezone, location, places, curated entries,
    /// people profiles, uncurated user memories, and knowledge graph relations.
    pub async fn user_profile(&self) -> Result<UserProfile> {
        let kind = self
            .memory_backend_kind()
            .await
            .unwrap_or(crate::protocol::MemoryBackendKind::Native);
        let is_native = kind == crate::protocol::MemoryBackendKind::Native;
        let today = self.today().await;

        let audit_fut = async {
            if is_native {
                self.memory_audit().await
            } else {
                Ok(crate::protocol::MemoryAudit {
                    links: Vec::new(),
                    reviewed: Vec::new(),
                })
            }
        };
        let memories_fut = async {
            if is_native {
                self.memory_rows().await
            } else {
                // Read at most one bounded page of user-scoped conclusions and degrade to empty
                // if the external backend is offline or rejects credentials, so local Profile
                // data and `@person` mentions keep working.
                let read = async {
                    let provider = self.memory_provider().await?;
                    let hits = provider
                        .search(
                            "",
                            None,
                            Some(&crate::store::Scope::User),
                            100,
                            false,
                            today,
                        )
                        .await?;
                    anyhow::Ok(
                        hits.into_iter()
                            .map(|h| crate::store::MemoryRow {
                                id: h.id,
                                content: h.content,
                                category: h.category,
                                source: h.source,
                                updated_at: h.date,
                                valid: h.valid,
                                origin: None,
                                core: false,
                                scope: h.scope,
                                at: chrono::Utc::now(),
                                kind: h.kind,
                                merged_into: None,
                                refs: h.refs,
                            })
                            .collect::<Vec<_>>(),
                    )
                }
                .await;
                match read {
                    Ok(rows) => Ok(rows),
                    Err(error) => {
                        log::warn!(
                            "external memory backend unavailable while building user profile; returning local profile; user={} error={error:#}",
                            self.id
                        );
                        Ok(Vec::new())
                    }
                }
            }
        };

        let (saved_tz, location, places, stored_entries, stored_people, memories, audit, curation) =
            tokio::try_join!(
                self.saved_timezone(),
                self.get_location(),
                self.list_places(),
                self.list_profile_entries(),
                self.list_person_profiles(),
                memories_fut,
                audit_fut,
                self.profile_curation_state(),
            )?;

        let live = curator::live_activity(self.id());
        let (curating, activity, last_summary) = match live {
            Some(events) => (true, events, None),
            None => (false, curation.activity, curation.summary),
        };

        Ok(view::assemble(
            saved_tz,
            location,
            places,
            stored_entries,
            stored_people,
            &memories,
            &audit.links,
            today,
            curation.curated_at,
            curating,
            activity,
            last_summary,
        ))
    }

    /// Saves a user-edited or newly added profile entry, keeping its backing user memory in sync.
    pub async fn save_user_profile_entry(
        &self,
        id: Option<&str>,
        section: ProfileSection,
        text: &str,
        detail: Option<&str>,
    ) -> Result<ProfileEntry> {
        let category = view::section_memory_category(section);
        let caps = self.memory_capabilities().await?;

        // Editing an uncurated live memory row promotes it into a user-owned profile entry and
        // updates (or replaces on immutable backends) the underlying memory.
        if let Some(mem_id) = id.and_then(|raw| raw.strip_prefix(view::MEMORY_PREFIX)) {
            let (backing_id, old_to_forget) = if caps.in_place_update {
                let _ = self.edit_memory(mem_id, text).await?;
                (mem_id.to_owned(), None)
            } else {
                let new_id = self
                    .remember(Fact {
                        content: text,
                        category: Some(category),
                        source: MemorySource::User {},
                        valid: None,
                        origin: None,
                        scope: Some(Scope::User),
                        at: None,
                        kind: None,
                        refs: Vec::new(),
                    })
                    .await?
                    .id;
                let forget_id = (new_id != mem_id).then(|| mem_id.to_owned());
                (new_id, forget_id)
            };
            let saved = self
                .upsert_profile_entry(NewProfileEntry {
                    id: None,
                    section,
                    text,
                    detail,
                    source: ProfileSource::User,
                    memory_ids: &[backing_id],
                })
                .await?;
            if let Some(old_id) = old_to_forget {
                let _ = self.forget(&old_id).await;
            }
            return Ok(view::entry_view(saved));
        }

        let existing_uuid = id.and_then(|raw| Uuid::parse_str(raw).ok());
        let existing = match existing_uuid {
            Some(uuid) => self.get_profile_entry(uuid).await?,
            None => None,
        };

        let kept = existing
            .as_ref()
            .map_or(&[][..], |prev| prev.memory_ids.as_slice());
        let mut old_to_forget: Option<String> = None;
        let memory_ids = match kept {
            [] => {
                let remembered = self
                    .remember(Fact {
                        content: text,
                        category: Some(category),
                        source: MemorySource::User {},
                        valid: None,
                        origin: None,
                        scope: Some(Scope::User),
                        at: None,
                        kind: None,
                        refs: Vec::new(),
                    })
                    .await?;
                vec![remembered.id]
            }
            [only] => {
                if caps.in_place_update {
                    let _ = self.edit_memory(only, text).await?;
                    kept.to_vec()
                } else {
                    let remembered = self
                        .remember(Fact {
                            content: text,
                            category: Some(category),
                            source: MemorySource::User {},
                            valid: None,
                            origin: None,
                            scope: Some(Scope::User),
                            at: None,
                            kind: None,
                            refs: Vec::new(),
                        })
                        .await?;
                    if remembered.id != *only {
                        old_to_forget = Some(only.clone());
                    }
                    vec![remembered.id]
                }
            }
            _ => kept.to_vec(),
        };

        let saved = self
            .upsert_profile_entry(NewProfileEntry {
                id: existing.map(|row| row.id),
                section,
                text,
                detail,
                source: ProfileSource::User,
                memory_ids: &memory_ids,
            })
            .await?;
        if let Some(old_id) = old_to_forget {
            let _ = self.forget(&old_id).await;
        }
        Ok(view::entry_view(saved))
    }

    /// Deletes a profile entry (or its backing live memory if uncurated).
    pub async fn remove_user_profile_entry(&self, id: &str) -> Result<bool> {
        if let Some(mem_id) = id.strip_prefix(view::MEMORY_PREFIX) {
            return self.forget(mem_id).await;
        }

        let Ok(uuid) = Uuid::parse_str(id) else {
            return Ok(false);
        };
        let Some(deleted) = self.delete_profile_entry(uuid).await? else {
            return Ok(false);
        };

        // If the user explicitly deleted a user-created entry backed by a single memory, forget it
        // too so it does not resurface as an uncurated live memory row.
        if deleted.memory_ids.len() == 1 {
            let _ = self.forget(&deleted.memory_ids[0]).await?;
        }

        Ok(true)
    }

    /// Saves a user-edited or newly added person profile, preserving linked memories and recording
    /// a user memory so the chat assistant knows about the person too.
    #[allow(clippy::too_many_arguments)]
    pub async fn save_user_person_profile(
        &self,
        id: Option<&str>,
        entity_id: Option<Uuid>,
        name: &str,
        relation: &str,
        summary: &str,
        aliases: &[String],
        facts: &[String],
        relations: &[crate::protocol::PersonRelation],
    ) -> Result<PersonProfile> {
        let mut resolved_entity = entity_id;
        let existing_uuid = match id {
            Some(raw) if raw.starts_with(view::ENTITY_PREFIX) => {
                if resolved_entity.is_none() {
                    resolved_entity = raw
                        .strip_prefix(view::ENTITY_PREFIX)
                        .and_then(|s| Uuid::parse_str(s).ok());
                }
                None
            }
            Some(raw) => Uuid::parse_str(raw).ok(),
            None => None,
        };

        let existing = match existing_uuid {
            Some(uuid) => self.get_person_profile(uuid).await?,
            None => match resolved_entity {
                Some(eid) => self.person_profile_by_entity(eid).await?,
                None => None,
            },
        };

        let mut memory_ids = existing
            .as_ref()
            .map(|row| row.memory_ids.clone())
            .unwrap_or_default();

        if memory_ids.is_empty() {
            let note = person_memory_sentence(name, relation, summary);
            let remembered = self
                .remember(Fact {
                    content: &note,
                    category: Some("people"),
                    source: MemorySource::User {},
                    valid: None,
                    origin: None,
                    scope: Some(Scope::User),
                    at: None,
                    kind: None,
                    refs: Vec::new(),
                })
                .await?;
            memory_ids.push(remembered.id);
        }

        let saved = self
            .upsert_person_profile(NewPersonProfile {
                id: existing.map(|row| row.id),
                entity_id: resolved_entity,
                name,
                relation,
                summary,
                aliases,
                facts,
                relations,
                memory_ids: &memory_ids,
                source: ProfileSource::User,
            })
            .await?;
        Ok(view::person_view(saved))
    }

    /// Deletes a stored person profile by UUID.
    pub async fn remove_user_person_profile(&self, id: &str) -> Result<bool> {
        let Ok(uuid) = Uuid::parse_str(id) else {
            return Ok(false);
        };
        Ok(self.delete_person_profile(uuid).await?.is_some())
    }
}

fn person_memory_sentence(name: &str, relation: &str, summary: &str) -> String {
    let relation = relation.trim();
    let summary = summary.trim();

    match (relation.is_empty(), summary.is_empty()) {
        (false, false) => format!("{name} is the user's {relation}. {summary}"),
        (false, true) => format!("{name} is the user's {relation}."),
        (true, false) => format!("{name}: {summary}"),
        (true, true) => format!("{name} is someone in the user's life."),
    }
}
