//! Memories and skills as the user edits them.

use super::{User, UserKey};
use crate::{
    agent::metering::CallUsage,
    memory::memories::{Change, FILE_QUESTION, FILING, Learned, file_question_for},
    protocol::{
        AgentAction, AgentName, CompactionSettings, LanguageChoice, Memory, ModelUse,
        SpeakingLanguages,
    },
    store::{Fact, MemoryKind, MemoryRow, Noted, Pick, SkillPatch, SkillRow},
    tools::skill_folder,
    voice::stt::{Languages, SPEAKING_CHOICES},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use flashmind::llm::openrouter::JevUsage;
use flashmind::types::TokenUsage;
use std::fmt::Write;
use std::path::Path;
use uuid::Uuid;
use whatlang::Lang;

impl User {
    /// Keeps a change an agent made, for Settings > Usage.
    pub(crate) async fn note(
        &self,
        agent: AgentName,
        action: AgentAction,
        chat: Option<Uuid>,
        detail: Option<&str>,
    ) {
        let noted = Noted {
            agent,
            action,
            chat,
            detail,
        };
        self.store.note(self.key.as_ref(), noted).await;
    }

    /// Keeps each change `agent` made to memories.
    pub(crate) async fn note_learned(
        &self,
        agent: AgentName,
        chat: Option<Uuid>,
        learned: &[Learned],
    ) {
        for change in learned {
            let action = match change.change {
                Change::Stored => AgentAction::MemoryAdded,
                Change::Updated => AgentAction::MemoryUpdated,
                Change::Forgotten => AgentAction::MemoryForgotten,
            };
            self.note(agent, action, chat, Some(&change.content)).await;
        }
    }

    /// Keeps what one request to the decision model used to file memories.
    async fn count_filing(&self, model: &str, usage: &JevUsage) {
        let call = CallUsage {
            model: model.to_owned(),
            tokens: TokenUsage {
                prompt_tokens: usage.input_tokens,
                completion_tokens: usage.output_tokens,
                ..TokenUsage::default()
            },
            cost: usage.cost.unwrap_or_default(),
            charge: None,
            job: Some(ModelUse::Decisions),
            agent: Some(AgentName::CategoryFiler),
        };

        if let Err(error) = self.store.add_model_call(self.key.as_ref(), &call).await {
            log::warn!("unable to save the model call: {error}; user={self}");
        }
    }

    /// Stores a new memory, filed by Jev unless it has a category, and returns its id.
    pub async fn add_memory(&self, fact: Fact<'_>) -> Result<String> {
        let provider = self.memory_provider().await?;
        let caps = provider.capabilities();
        let fact = Fact {
            category: if caps.categories {
                self.category_of(&fact).await
            } else {
                fact.category
            },
            ..fact
        };
        let id = provider.store_fact(fact).await?;
        if caps.entity_graph {
            self.queue_indexing(&id);
        }
        Ok(id)
    }

    /// Files a memory as `kind`, which happened at `at`; returns whether it changed.
    pub(crate) async fn set_memory_kind(
        &self,
        id: &str,
        kind: MemoryKind,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        self.require_entity_graph("memory kind updates").await?;
        self.store.set_kind(&self.key, id, kind, at).await
    }

    /// Replaces a memory's text from the Memories screen; it then counts as stated by the user.
    pub async fn edit_memory(&self, id: &str, content: &str) -> Result<bool> {
        let provider = self.memory_provider().await?;
        let caps = provider.capabilities();
        let category = if caps.categories {
            self.file(content).await
        } else {
            None
        };
        let edited = provider.edit_fact(id, content, category).await?;
        if edited && caps.entity_graph {
            self.queue_indexing(id);
        }
        Ok(edited)
    }

    /// The category `fact` came with, or else Jev's.
    pub(super) async fn category_of<'a>(&self, fact: &Fact<'a>) -> Option<&'a str> {
        match fact.category {
            Some(category) => Some(category),
            None => self.file(fact.content).await,
        }
    }

    /// Jev's category for each of `contents` in one request; `None` when Jev is off or failed.
    pub(super) async fn file_each(&self, contents: &[&str]) -> Vec<Option<&'static str>> {
        let Some(decision) = self.decision() else {
            return vec![None; contents.len()];
        };

        match contents {
            [] => return Vec::new(),
            [content] => return vec![self.file(content).await],
            _ => {}
        }

        let mut state = String::from("Memories about the user:");

        for (number, content) in contents.iter().enumerate() {
            let _ = write!(state, "\n{}. {content}", number + 1);
        }

        let keys: Vec<String> = (1..=contents.len()).map(|n| n.to_string()).collect();
        let asked: Vec<String> = keys.iter().map(|key| file_question_for(key)).collect();
        let questions: Vec<(&str, &str)> = keys
            .iter()
            .zip(&asked)
            .map(|(key, question)| (key.as_str(), question.as_str()))
            .collect();
        match decision.choose_each(&state, &questions, &FILING).await {
            Ok((filed, response)) => {
                self.count_filing(&response.model, &response.usage).await;
                keys.iter().map(|key| filed.get(key).copied()).collect()
            }
            Err(error) => {
                log::warn!("unable to file memories: {error}; user={self}");
                vec![None; contents.len()]
            }
        }
    }

    /// Jev's category for a memory, `None` when Jev is not set up or failed.
    pub(super) async fn file(&self, content: &str) -> Option<&'static str> {
        let decision = self.decision()?;

        match decision.choose(content, FILE_QUESTION, &FILING).await {
            Ok((category, response)) => {
                self.count_filing(&response.model, &response.usage).await;
                Some(category)
            }
            Err(error) => {
                log::warn!("unable to file a memory: {error}; user={self}");
                None
            }
        }
    }

    /// Every memory of the user, most recently changed first.
    pub async fn memory_rows(&self) -> Result<Vec<MemoryRow>> {
        self.memory_provider().await?.list_rows().await
    }

    /// The memories of the user in `pick`, most recently changed first.
    pub(crate) async fn picked_memories(&self, pick: Pick) -> Result<Vec<MemoryRow>> {
        self.store.memory_rows(&self.key, pick).await
    }

    /// When each memory in `pick` last changed.
    pub(crate) async fn memory_changes(&self, pick: Pick) -> Result<Vec<Option<DateTime<Utc>>>> {
        self.store.memory_changes(&self.key, pick).await
    }

    /// The `limit` most recently changed memories that are not over.
    pub(crate) async fn newest_memories(&self, limit: usize) -> Result<Vec<MemoryRow>> {
        let provider = self.memory_provider().await?;
        if provider.capabilities().native_background_sweeps {
            let today = self.today().await;
            return self
                .store
                .newest_memories(&self.key, today, None, None, limit)
                .await;
        }

        let mut rows = provider.list_rows().await?;
        rows.truncate(limit);
        Ok(rows)
    }

    /// The memory profile for a chat's context, `None` when it is empty.
    pub async fn memory_profile(&self) -> Result<Option<String>> {
        self.memory_provider()
            .await?
            .memory_profile(self.today().await)
            .await
    }

    /// What to tell the model about the languages the user speaks: the ones
    /// they picked in Settings, else the memory saying so, if there is one.
    pub async fn spoken_languages(&self) -> Result<Option<String>> {
        let picked = self.picked_languages().await?;

        if !picked.is_empty() {
            return Ok(Some(only_speaks(&picked)));
        }

        self.remembered_languages().await
    }

    /// The memory saying which languages the user speaks, if there is one.
    pub async fn remembered_languages(&self) -> Result<Option<String>> {
        let today = self.today().await;
        self.memory_provider()
            .await?
            .remembered_languages(today)
            .await
    }

    /// The languages transcription listens for: the ones the user picked,
    /// else those their memory names.
    pub async fn heard_languages(&self) -> Result<Languages> {
        let picked = self.picked_languages().await?;

        if !picked.is_empty() {
            return Ok(picked);
        }

        let remembered = match self.remembered_languages().await {
            Ok(remembered) => remembered,
            Err(error) => {
                log::warn!("unable to read remembered languages: {error:#}; user={self}");
                None
            }
        };
        Ok(remembered
            .as_deref()
            .map(Languages::named_in)
            .unwrap_or_default())
    }

    /// The languages the user picked in Settings; empty for automatic.
    pub async fn picked_languages(&self) -> Result<Languages> {
        let codes = self.store.speaking_languages(&self.key).await?;

        // Codes were checked when saved; one no longer offered goes back to automatic.
        Ok(
            Languages::try_from(codes.as_slice()).unwrap_or_else(|error| {
                log::warn!("ignoring the user's languages: {error}; user={self}");
                Languages::default()
            }),
        )
    }

    /// The languages setting as Settings shows it.
    pub async fn speaking_languages(&self) -> Result<SpeakingLanguages> {
        let named = |langs: &[Lang]| -> Vec<LanguageChoice> {
            langs
                .iter()
                .map(|lang| LanguageChoice {
                    code: lang.code().to_owned(),
                    name: lang.eng_name().to_owned(),
                })
                .collect()
        };
        let picked = self.picked_languages().await?;
        let remembered = match self.remembered_languages().await {
            Ok(remembered) => remembered,
            Err(error) => {
                log::warn!("unable to read remembered languages: {error:#}; user={self}");
                None
            }
        };
        let automatic = remembered
            .as_deref()
            .map(Languages::named_in)
            .unwrap_or_default();

        Ok(SpeakingLanguages {
            languages: picked
                .all()
                .iter()
                .map(|lang| lang.code().to_owned())
                .collect(),
            automatic: named(automatic.all()),
            choices: named(SPEAKING_CHOICES),
        })
    }

    /// The user speaks only `languages` from now on; none goes back to automatic.
    pub async fn set_speaking_languages(&self, languages: &Languages) -> Result<()> {
        let codes: Vec<&str> = languages.all().iter().map(|lang| lang.code()).collect();
        self.store.set_speaking_languages(&self.key, &codes).await?;
        log::info!("the user picked their languages; user={self} languages={languages}");
        Ok(())
    }

    /// What the user wrote for the assistant in Settings; empty for none.
    pub async fn custom_instructions(&self) -> Result<String> {
        self.store.custom_instructions(&self.key).await
    }

    /// Saves what the user wrote for the assistant; empty for none.
    pub async fn set_custom_instructions(&self, text: &str) -> Result<()> {
        self.store.set_custom_instructions(&self.key, text).await?;
        log::info!(
            "the user changed their instructions; user={self} bytes={}",
            text.len()
        );
        Ok(())
    }

    /// Saves when the user's chats compact on their own.
    pub async fn set_compaction_settings(&self, settings: &CompactionSettings) -> Result<()> {
        self.store
            .set_compaction_settings(&self.key, settings)
            .await?;
        log::info!(
            "the user changed auto-compact; user={self} enabled={} percent={} cap={}",
            settings.enabled,
            settings.percent,
            settings.cap_tokens
        );
        Ok(())
    }

    /// How closely a memory must match before automatic recall includes it.
    pub async fn recall_sensitivity(&self) -> Result<crate::protocol::RecallSensitivity> {
        self.store.recall_sensitivity(&self.key).await
    }

    /// Saves how closely a memory must match before automatic recall includes it.
    pub async fn set_recall_sensitivity(
        &self,
        sensitivity: crate::protocol::RecallSensitivity,
    ) -> Result<()> {
        self.store
            .set_recall_sensitivity(&self.key, sensitivity)
            .await?;
        log::info!("the user changed recall sensitivity; user={self} sensitivity={sensitivity}");
        Ok(())
    }

    /// Deletes a memory; `false` when the user has no memory with `id`.
    pub async fn forget(&self, id: &str) -> Result<bool> {
        self.memory_provider().await?.forget(id).await
    }

    /// Deletes every memory of a user and returns how many there were.
    pub async fn forget_all(&self) -> Result<u64> {
        self.memory_provider().await?.forget_all().await
    }

    /// The user's own skills, as Thingy reads and learns them.
    pub fn skill_owner(&self) -> UserKey {
        self.key.clone()
    }

    /// The user's skills, for the Skills screen.
    pub async fn visible_skills(&self) -> Result<Vec<SkillRow>> {
        self.store.visible_skills(&self.key).await
    }

    /// Changes one of the user's skills; `None` when there is no such skill.
    pub async fn edit_skill(&self, id: Uuid, change: SkillPatch<'_>) -> Result<Option<SkillRow>> {
        self.store.edit_skill(&self.key, id, change).await
    }

    pub async fn delete_skill(&self, id: Uuid) -> Result<bool> {
        let deleted = self.store.delete_skill(&self.key, id).await?;

        if deleted {
            skill_folder::remove(Path::new(skill_folder::ROOT), id).await;
        }

        Ok(deleted)
    }

    /// Puts back the version before the skill's last change.
    pub async fn undo_skill(&self, id: Uuid) -> Result<Option<SkillRow>> {
        self.store.undo_skill(&self.key, id).await
    }

    /// Every memory for the Memories screen, most recently changed first.
    pub async fn list_memories(&self) -> Result<Vec<Memory>> {
        let rows = self.memory_provider().await?.list_rows().await?;
        self.store.memories_from_rows(&self.key, rows).await
    }
}

/// What the model reads when the user picked their languages, such as
/// "Speaks only English and Spanish (their setting).".
fn only_speaks(languages: &Languages) -> String {
    let names: Vec<&str> = languages.all().iter().map(|lang| lang.eng_name()).collect();
    let names = match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    };
    format!("Speaks only {names} (their setting).")
}
