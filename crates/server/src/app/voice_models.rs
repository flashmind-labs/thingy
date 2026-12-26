//! The models that hear and speak for the assistant, and the owner's picks of
//! them. Kept in `server_settings`, as the picks of the other jobs are.

use super::{App, server_keys::build_realtime};
use crate::{
    AsyncMutex,
    account::user::User,
    protocol::{
        ApiError, ServerServiceKey, VoiceJob, VoiceModelBlock, VoiceModelChoice, VoiceModelSetting,
        VoiceModels,
    },
    tools::media::VoiceList,
    voice::{
        GEORGE, SpeechPick,
        stt::{ElevenLabsStt, RealtimeStt, RecordedStt},
    },
};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{NaiveDate, NaiveTime};
use flashmind::llm::MistralProvider;
use regex::Regex;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fmt,
    str::FromStr,
    sync::{Arc, LazyLock, PoisonError},
    time::{Duration, Instant},
};

const OPENROUTER_API: &str = "https://openrouter.ai/api/v1";
/// How long the lists are kept: short, as the owner may change the account's
/// privacy settings and look again.
const LISTED_FOR: Duration = Duration::from_secs(5 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// The live models' ids. They run on their maker's own API, and ElevenLabs'
/// also through OpenRouter.
const LIVE_ELEVENLABS: &str = "live:elevenlabs";
const LIVE_MISTRAL: &str = "live:mistral";

/// The models Settings recommends, best first, by Artificial Analysis' word
/// error rates and speech arena (December 2026).
const SUGGESTED_INPUT: [&str; 6] = [
    LIVE_ELEVENLABS,
    LIVE_MISTRAL,
    "elevenlabs/scribe-v3",
    "microsoft/mai-transcribe-2.5",
    "mistralai/voxtral-small-transcribe-3-1",
    "mistralai/voxtral-mini-transcribe-3-1",
];
const SUGGESTED_SPEECH: [&str; 4] = [
    "elevenlabs/eleven-v4-turbo",
    "mistralai/voxtral-mini-tts-3-1",
    "elevenlabs/eleven-v4",
    "speechify/simba-3.5",
];

/// How many languages a model knows, as its maker says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Languages {
    Exactly(u32),
    AtLeast(u32),
    Unsaid,
}

/// What OpenRouter does not list about a model, from its maker's own pages.
struct Fact {
    id: &'static str,
    languages: Languages,
    /// The day it came out, where OpenRouter listed it much later.
    released: Option<&'static str>,
}

const fn fact(id: &'static str, languages: Languages, released: Option<&'static str>) -> Fact {
    Fact {
        id,
        languages,
        released,
    }
}

use Languages::{AtLeast, Exactly, Unsaid};

const FACTS: &[Fact] = &[
    fact(LIVE_ELEVENLABS, AtLeast(90), Some("2026-11-10")),
    fact(LIVE_MISTRAL, Exactly(46), Some("2026-12-21")),
    fact("inworld/inworld-stt-1.5", Exactly(30), None),
    fact("mistralai/voxtral-small-transcribe-3-1", Exactly(54), None),
    fact("mistralai/voxtral-mini-transcribe-3-1", Exactly(54), None),
    fact("mistralai/voxtral-small-transcribe-3-0", Exactly(54), None),
    fact("mistralai/voxtral-mini-transcribe-3-0", Exactly(54), None),
    fact(
        "mistralai/voxtral-mini-transcribe",
        Exactly(13),
        Some("2026-02-04"),
    ),
    fact(
        "mistralai/voxtral-small-24b-2507-stt",
        Exactly(8),
        Some("2025-07-15"),
    ),
    fact(
        "mistralai/voxtral-mini-3b-2507",
        Exactly(8),
        Some("2025-07-15"),
    ),
    fact("stepfun/stepaudio-3-asr-max", Exactly(6), None),
    fact("cohere/transcribe-2", Exactly(14), None),
    fact("cohere/transcribe-2-nano", Exactly(14), None),
    fact("qwen/qwen-audio-3.1-asr-flash", Exactly(59), None),
    fact("qwen/qwen3-asr-1.7b", Exactly(30), Some("2026-01-29")),
    fact("qwen/qwen3-asr-0.6b", Exactly(30), Some("2026-01-29")),
    fact("fish-audio/transcribe-2-pro:free", Exactly(39), None),
    fact("x-ai/grok-stt-2.0", AtLeast(38), None),
    fact("moondream/parakeet-ultra", Exactly(25), None),
    fact(
        "nvidia/parakeet-tdt-0.6b-v3",
        Exactly(25),
        Some("2025-08-14"),
    ),
    fact(
        "nvidia/nemotron-3.5-asr-streaming-multilingual-0.6b",
        AtLeast(40),
        Some("2026-06-04"),
    ),
    fact("assemblyai/universal-3-6-pro", Exactly(32), None),
    fact("assemblyai/universal-3-5-pro", Exactly(18), None),
    fact("elevenlabs/scribe-v2", AtLeast(90), Some("2026-01-09")),
    fact(
        "elevenlabs/scribe-v2-medical",
        AtLeast(90),
        Some("2026-09-11"),
    ),
    fact("google/gemini-3.5-transcribe", AtLeast(85), None),
    fact("google/chirp-3", Exactly(83), Some("2025-10-13")),
    fact("meta/muse-voice-transcribe-1.0", Exactly(25), None),
    fact("deepgram/nova-3", Exactly(100), Some("2025-02-12")),
    fact("openai/whisper-1", Exactly(98), Some("2023-03-01")),
    fact("openai/whisper-large-v3", AtLeast(99), Some("2023-11-06")),
    fact(
        "openai/whisper-large-v3-turbo",
        AtLeast(99),
        Some("2024-10-01"),
    ),
    fact("openai/gpt-4o-transcribe", Unsaid, Some("2025-03-20")),
    fact("openai/gpt-4o-mini-transcribe", Unsaid, Some("2025-03-20")),
];

/// Models older than the day OpenRouter gives, whose own day is not known here.
/// They show none, so they do not pass for new.
const UNDATED: [&str; 13] = [
    "canopylabs/orpheus-3b-0.1-ft",
    "deepgram/aura-2",
    "elevenlabs/eleven-flash-v2",
    "elevenlabs/eleven-flash-v2.5",
    "elevenlabs/eleven-multilingual-v2",
    "elevenlabs/eleven-turbo-v2",
    "elevenlabs/eleven-turbo-v2.5",
    "elevenlabs/eleven-v3",
    "elevenlabs/eleven-v3-conversational",
    "fish-audio/transcribe-1",
    "hexgrad/kokoro-82m",
    "minimax/speech-2.8-hd",
    "sesame/csm-1b",
];

fn fact_of(id: &str) -> Option<&'static Fact> {
    FACTS.iter().find(|fact| fact.id == id)
}

/// The model that turns speech into words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum VoiceInput {
    /// ElevenLabs' realtime model, with the server's ElevenLabs key.
    ElevenLabs,
    /// Mistral's realtime model, with the server's Mistral key.
    Mistral,
    /// An OpenRouter model that takes recordings, a phrase at a time.
    Recorded(String),
}

/// An id that names no voice model.
#[derive(Debug, thiserror::Error)]
#[error("\"{0}\" is not a voice model id")]
pub(super) struct UnknownVoiceInput(String);

impl FromStr for VoiceInput {
    type Err = UnknownVoiceInput;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        match id {
            LIVE_ELEVENLABS => Ok(Self::ElevenLabs),
            LIVE_MISTRAL => Ok(Self::Mistral),
            _ if id.contains('/') && !id.contains(char::is_whitespace) => {
                Ok(Self::Recorded(id.to_owned()))
            }
            _ => Err(UnknownVoiceInput(id.to_owned())),
        }
    }
}

impl fmt::Display for VoiceInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ElevenLabs => LIVE_ELEVENLABS,
            Self::Mistral => LIVE_MISTRAL,
            Self::Recorded(id) => id,
        })
    }
}

/// OpenRouter's voice models, asked for at most once in `LISTED_FOR`.
#[derive(Default)]
pub(super) struct VoiceCatalog {
    listed: AsyncMutex<Option<Listing>>,
}

struct Listing {
    at: Instant,
    voice: Arc<Listed>,
}

#[derive(Default)]
struct Listed {
    input: Vec<VoiceModelChoice>,
    speech: Vec<VoiceModelChoice>,
}

impl VoiceCatalog {
    pub(super) async fn clear(&self) {
        *self.listed.lock().await = None;
    }

    /// The models listed, those the account behind `key` may not use marked
    /// so. Empty when OpenRouter does not answer and never did.
    async fn get(&self, key: Option<SecretString>) -> Arc<Listed> {
        let mut listed = self.listed.lock().await;

        if let Some(listing) = listed.as_ref()
            && listing.at.elapsed() < LISTED_FOR
        {
            return listing.voice.clone();
        }

        match fetch(key.as_ref()).await {
            Ok(voice) => {
                let voice = Arc::new(voice);
                *listed = Some(Listing {
                    at: Instant::now(),
                    voice: voice.clone(),
                });
                voice
            }
            Err(error) => {
                log::warn!("OpenRouter did not list its voice models: {error:#}");
                // An old list beats none.
                listed
                    .as_ref()
                    .map(|listing| listing.voice.clone())
                    .unwrap_or_default()
            }
        }
    }

    /// Lists `input` and `speech` instead of asking OpenRouter.
    #[cfg(test)]
    async fn fill(&self, input: Vec<VoiceModelChoice>, speech: Vec<VoiceModelChoice>) {
        *self.listed.lock().await = Some(Listing {
            at: Instant::now(),
            voice: Arc::new(Listed { input, speech }),
        });
    }
}

/// The voices of OpenRouter's speech models, for the tools that make audio.
struct OpenRouterVoices {
    catalog: Arc<VoiceCatalog>,
    key: Option<SecretString>,
}

#[async_trait]
impl VoiceList for OpenRouterVoices {
    async fn voices(&self, model: &str) -> Vec<String> {
        let listed = self.catalog.get(self.key.clone()).await;
        listed
            .speech
            .iter()
            .find(|choice| choice.id == model)
            .map(|choice| choice.voices.clone())
            .unwrap_or_default()
    }
}

impl App {
    pub(super) fn openrouter_voices(&self) -> Arc<dyn VoiceList> {
        Arc::new(OpenRouterVoices {
            catalog: self.voice_catalog.clone(),
            key: self
                .provider_auth
                .as_ref()
                .and_then(|auth| auth.openrouter_key()),
        })
    }
}

async fn fetch(key: Option<&SecretString>) -> Result<Listed> {
    let client = thingy_proto::https::client()
        .timeout(LIST_TIMEOUT)
        .build()?;
    let ask = async |kind: &str| -> Result<Vec<VoiceModelChoice>> {
        let list = async |path: &str, key: Option<&SecretString>| -> Result<Vec<Entry>> {
            let url = format!("{OPENROUTER_API}/{path}?output_modalities={kind}");
            let mut request = client.get(url);

            if let Some(key) = key {
                request = request.bearer_auth(key.expose_secret());
            }

            let entries: Entries = request.send().await?.error_for_status()?.json().await?;
            Ok(entries.data)
        };
        // The second list holds only what the account's privacy settings allow.
        let (all, allowed) = tokio::join!(list("models", None), async {
            match key {
                Some(key) => Some(list("models/user", Some(key)).await),
                None => None,
            }
        });
        let allowed = match allowed {
            Some(Ok(allowed)) => Some(allowed.into_iter().map(|entry| entry.id).collect()),
            Some(Err(error)) => {
                log::warn!("OpenRouter did not say which voice models it allows: {error:#}");
                None
            }
            None => None,
        };
        Ok(choices(all?, allowed.as_ref()))
    };
    let (input, speech) = tokio::try_join!(ask("transcription"), ask("speech"))?;

    Ok(Listed {
        input: ranked(input, &SUGGESTED_INPUT),
        // Speech is asked for by voice and as MP3, which Google's models do not give.
        speech: ranked(
            speech
                .into_iter()
                .filter(|model| !model.voices.is_empty() && !model.id.starts_with("google/"))
                .collect(),
            &SUGGESTED_SPEECH,
        ),
    })
}

#[derive(Deserialize)]
struct Entries {
    data: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    #[serde(default)]
    canonical_slug: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    created: Option<i64>,
    #[serde(default)]
    supported_voices: Option<Vec<String>>,
}

/// `entries` as the picker lists them; one that `allowed` lacks is blocked.
/// Leaves out the variants that answer late.
fn choices(entries: Vec<Entry>, allowed: Option<&HashSet<String>>) -> Vec<VoiceModelChoice> {
    entries
        .into_iter()
        .filter(|entry| !entry.id.ends_with(":batch") && !entry.id.ends_with("-filetrans"))
        .map(|entry| {
            let fact = fact_of(&entry.id);
            let languages = fact.map_or_else(
                || languages_in(entry.description.as_deref().unwrap_or_default()),
                |fact| fact.languages,
            );
            let released = fact
                .and_then(|fact| fact.released)
                .and_then(|day| midnight(day, "%Y-%m-%d"))
                .or_else(|| slug_day(&entry.canonical_slug))
                .or(entry.created)
                .filter(|_| !UNDATED.contains(&entry.id.as_str()));
            let blocked = allowed
                .is_some_and(|allowed| !allowed.contains(&entry.id))
                .then_some(VoiceModelBlock::Privacy);

            VoiceModelChoice {
                name: entry.name.unwrap_or_else(|| entry.id.clone()),
                voices: entry.supported_voices.unwrap_or_default(),
                live: false,
                blocked,
                ..choice(entry.id, languages, released)
            }
        })
        .collect()
}

/// A choice with its language count and nothing else known.
fn choice(id: String, languages: Languages, released: Option<i64>) -> VoiceModelChoice {
    let (languages, more_languages) = match languages {
        Exactly(count) => (Some(count), false),
        AtLeast(count) => (Some(count), true),
        Unsaid => (None, false),
    };

    VoiceModelChoice {
        name: id.clone(),
        id,
        live: false,
        suggested: false,
        languages,
        more_languages,
        released,
        voices: Vec::new(),
        blocked: None,
    }
}

/// The count in a description that says "60 languages", "90+ languages" or
/// "more than 40 languages".
fn languages_in(description: &str) -> Languages {
    static COUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(more than |over )?(\d{1,3})(\+)? languages\b")
            .expect("the pattern is valid")
    });
    let Some(found) = COUNT.captures(description) else {
        return Unsaid;
    };
    let Ok(count) = found[2].parse() else {
        return Unsaid;
    };

    if found.get(1).is_some() || found.get(3).is_some() {
        AtLeast(count)
    } else {
        Exactly(count)
    }
}

/// The day a slug such as `vendor/model-20261110` ends with.
fn slug_day(slug: &str) -> Option<i64> {
    let day = slug.rsplit('-').next().filter(|day| day.len() == 8)?;
    midnight(day, "%Y%m%d")
}

fn midnight(day: &str, format: &str) -> Option<i64> {
    let day = NaiveDate::parse_from_str(day, format).ok()?;
    Some(day.and_time(NaiveTime::MIN).and_utc().timestamp())
}

/// The recommended models first, in their order, then the newest.
fn ranked(mut models: Vec<VoiceModelChoice>, suggested: &[&str]) -> Vec<VoiceModelChoice> {
    let rank = |id: &str| suggested.iter().position(|entry| *entry == id);

    for model in &mut models {
        model.suggested = rank(&model.id).is_some();
    }

    models.sort_by_key(|model| {
        (
            rank(&model.id).unwrap_or(usize::MAX),
            std::cmp::Reverse(model.released),
        )
    });
    models
}

/// The name of a model the server's config names, such as `eleven_v4_turbo`.
fn config_name(maker: &str, model: &str) -> String {
    match model {
        "scribe_v3_live" => "ElevenLabs: Scribe v3 Live".to_owned(),
        "eleven_v4_turbo" => "ElevenLabs: Eleven v4 Turbo".to_owned(),
        "voxtral-mini-transcribe-realtime-3-1" => {
            "Mistral: Voxtral Mini Transcribe Realtime 3.1".to_owned()
        }
        "voxtral-mini-transcribe-realtime-3-0" => {
            "Mistral: Voxtral Mini Transcribe Realtime 3".to_owned()
        }
        _ => format!("{maker}: {model}"),
    }
}

impl App {
    /// Reads the owner's picks of voice models, once at start.
    pub async fn load_voice_models(&self) -> Result<()> {
        if let Some(id) = self.store.voice_input_model().await? {
            match id.parse() {
                Ok(input) => self.use_voice_input(Some(input)),
                Err(error) => log::warn!("ignoring the saved voice input model: {error}"),
            }
        }

        self.voice.set_speech_pick(self.store.speech_pick().await?);
        Ok(())
    }

    /// The server's speech-to-text backend for dictation and live mode.
    pub(crate) fn realtime_stt(&self) -> Arc<dyn RealtimeStt> {
        match self.voice_input() {
            Some(VoiceInput::Recorded(model)) => {
                Arc::new(RecordedStt::new(self.voice.clone(), model))
            }
            Some(VoiceInput::ElevenLabs) => {
                self.relayed_stt().unwrap_or_else(|| self.own_key_stt())
            }
            Some(VoiceInput::Mistral) | None => self.own_key_stt(),
        }
    }

    /// The live backend built from the server's own maker keys.
    fn own_key_stt(&self) -> Arc<dyn RealtimeStt> {
        self.realtime
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Builds the live backend again, after a key or the pick changed.
    pub(super) fn rebuild_realtime(&self) {
        let mistral = self
            .server_keys
            .key(ServerServiceKey::Mistral)
            .map(|key| Arc::new(MistralProvider::new(key)));
        // ElevenLabs goes first when both have a key, unless Mistral is picked.
        let elevenlabs = self
            .server_keys
            .key(ServerServiceKey::ElevenLabs)
            .filter(|_| self.voice_input() != Some(VoiceInput::Mistral));
        *self
            .realtime
            .write()
            .unwrap_or_else(PoisonError::into_inner) =
            build_realtime(elevenlabs.as_ref(), mistral.as_ref(), self.voice.config());
    }

    /// ElevenLabs' live model through OpenRouter, for a pick of it with no
    /// ElevenLabs key. Built for each use, as the OpenRouter key changes
    /// while the server runs.
    fn relayed_stt(&self) -> Option<Arc<dyn RealtimeStt>> {
        if self.server_keys.key(ServerServiceKey::ElevenLabs).is_some() {
            return None;
        }

        let config = self.voice.config();
        self.credits.key().map(|key| {
            Arc::new(ElevenLabsStt::through_openrouter(
                key,
                config.elevenlabs_realtime_model.clone(),
                config.elevenlabs_silence_secs,
            )) as Arc<dyn RealtimeStt>
        })
    }

    fn use_voice_input(&self, pick: Option<VoiceInput>) {
        self.voice.set_recordings_pick(match &pick {
            Some(VoiceInput::Recorded(model)) => Some(model.clone()),
            Some(VoiceInput::ElevenLabs | VoiceInput::Mistral) | None => None,
        });
        *self
            .voice_input_pick
            .write()
            .unwrap_or_else(PoisonError::into_inner) = pick;
        self.rebuild_realtime();
    }

    fn voice_input_pick(&self) -> Option<VoiceInput> {
        self.voice_input_pick
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What hears the user now: the pick while the server can run it, else
    /// the server's own. `None` when it has none, or a test set its own.
    fn voice_input(&self) -> Option<VoiceInput> {
        self.voice_input_pick()
            .filter(|input| self.can_hear_with(input))
            .or_else(|| self.default_voice_input())
    }

    /// A live model when the server has its maker's key, else a recorded one on OpenRouter.
    fn default_voice_input(&self) -> Option<VoiceInput> {
        let recorded = self
            .voice
            .config()
            .transcription_model
            .capability_name()
            .to_owned();
        [
            VoiceInput::ElevenLabs,
            VoiceInput::Mistral,
            VoiceInput::Recorded(recorded),
        ]
        .into_iter()
        // OpenRouter's live relay is only used when picked: it bills the
        // whole session, quiet included.
        .find(|input| match input {
            VoiceInput::ElevenLabs => self.server_keys.key(ServerServiceKey::ElevenLabs).is_some(),
            VoiceInput::Mistral | VoiceInput::Recorded(_) => self.can_hear_with(input),
        })
    }

    fn can_hear_with(&self, input: &VoiceInput) -> bool {
        match input {
            VoiceInput::ElevenLabs => {
                self.server_keys.key(ServerServiceKey::ElevenLabs).is_some()
                    || self.credits.key().is_some()
            }
            VoiceInput::Mistral => self.server_keys.key(ServerServiceKey::Mistral).is_some(),
            VoiceInput::Recorded(_) => self.credits.key().is_some(),
        }
    }

    /// The voice models in use and those the owner may pick, as `user` sees them.
    pub async fn voice_models(&self, user: &User) -> Result<VoiceModels> {
        let key = self.credits.key();
        let has_openrouter = key.is_some();
        let listed = self.voice_catalog.get(key).await;
        let offered = |models: &[VoiceModelChoice]| -> Vec<VoiceModelChoice> {
            models
                .iter()
                .cloned()
                .map(|model| VoiceModelChoice {
                    blocked: if has_openrouter {
                        model.blocked
                    } else {
                        Some(VoiceModelBlock::Key)
                    },
                    ..model
                })
                .collect()
        };
        let mut input_choices = self.live_choices();
        input_choices.extend(offered(&listed.input));
        let speech_choices = offered(&listed.speech);

        Ok(VoiceModels {
            can_change: self.is_owner(user).await?,
            input: self.input_setting(&input_choices),
            speech: self.speech_setting(&speech_choices),
            input_choices: ranked(input_choices, &SUGGESTED_INPUT),
            speech_choices,
        })
    }

    /// The models that show words as they are said.
    fn live_choices(&self) -> Vec<VoiceModelChoice> {
        let config = self.voice.config();
        [
            (
                VoiceInput::ElevenLabs,
                config_name("ElevenLabs", &config.elevenlabs_realtime_model),
            ),
            (
                VoiceInput::Mistral,
                config_name("Mistral", &config.realtime_model),
            ),
        ]
        .into_iter()
        .map(|(input, name)| {
            let id = input.to_string();
            let fact = fact_of(&id);
            let languages = fact.map_or(Unsaid, |fact| fact.languages);
            let released = fact
                .and_then(|fact| fact.released)
                .and_then(|day| midnight(day, "%Y-%m-%d"));

            VoiceModelChoice {
                name,
                live: true,
                blocked: (!self.can_hear_with(&input)).then_some(VoiceModelBlock::Key),
                ..choice(id, languages, released)
            }
        })
        .collect()
    }

    fn input_setting(&self, choices: &[VoiceModelChoice]) -> VoiceModelSetting {
        let id = |input: Option<VoiceInput>| input.map(|input| input.to_string());
        let model = id(self.voice_input()).unwrap_or_default();
        let picked = id(self.voice_input_pick()).is_some_and(|pick| pick == model);

        VoiceModelSetting {
            name: name_of(choices, &model),
            default_name: name_of(choices, &id(self.default_voice_input()).unwrap_or_default()),
            model,
            picked,
            voice: None,
        }
    }

    fn speech_setting(&self, choices: &[VoiceModelChoice]) -> VoiceModelSetting {
        let config = self.voice.config();
        let direct = self.voice.has_speaker();
        let own = config.speech();
        let default_name = if direct {
            config_name("ElevenLabs", &config.elevenlabs_speech_model)
        } else {
            name_of(choices, &own.model)
        };

        match self.voice.speech_pick() {
            Some(pick) => VoiceModelSetting {
                name: name_of(choices, &pick.model),
                model: pick.model,
                default_name,
                picked: true,
                voice: Some(pick.voice),
            },
            None => VoiceModelSetting {
                model: if direct {
                    config.elevenlabs_speech_model.clone()
                } else {
                    own.model
                },
                name: default_name.clone(),
                default_name,
                picked: false,
                voice: Some(match (direct, config.elevenlabs_voice.as_str()) {
                    (true, GEORGE) => "george".to_owned(),
                    (true, voice) => voice.to_owned(),
                    (false, _) => own.voice,
                }),
            },
        }
    }

    /// The owner picks `model` for `job`, and for speech one of its voices;
    /// `None` goes back to the server's own.
    pub async fn set_voice_model(
        &self,
        user: &User,
        job: VoiceJob,
        model: Option<String>,
        voice: Option<String>,
    ) -> Result<VoiceModels, ApiError> {
        if !self.is_owner(user).await? {
            return Err(ApiError::Unauthorized {});
        }

        let offered = self.voice_models(user).await?;

        match job {
            VoiceJob::Input => {
                let input = model
                    .as_deref()
                    .map(|id| {
                        pickable(&offered.input_choices, id)?;
                        id.parse::<VoiceInput>()
                            .map_err(|error| ApiError::bad_request(error.to_string()))
                    })
                    .transpose()?;
                self.store
                    .set_voice_input_model(model.as_deref(), user.id())
                    .await?;
                self.use_voice_input(input);
            }
            VoiceJob::Speech => {
                let pick = model
                    .map(|id| {
                        let listed = pickable(&offered.speech_choices, &id)?;
                        let voice = speech_voice(listed, voice)?;
                        Ok::<_, ApiError>(SpeechPick { model: id, voice })
                    })
                    .transpose()?;
                self.store.set_speech_pick(pick.as_ref(), user.id()).await?;
                self.voice.set_speech_pick(pick);
            }
            VoiceJob::Unknown => return Err(ApiError::bad_request("unknown voice job")),
        }

        log::info!("owner picked a voice model; user={user} job={job:?}");
        Ok(self.voice_models(user).await?)
    }
}

/// The voice asked for when `model` has it. With none asked for, George
/// where there is one, else its first.
fn speech_voice(model: &VoiceModelChoice, asked: Option<String>) -> Result<String, ApiError> {
    match asked {
        Some(voice) if model.voices.contains(&voice) => Ok(voice),
        Some(voice) => Err(ApiError::bad_request(format!(
            "{} has no voice \"{voice}\".",
            model.name
        ))),
        None => model
            .voices
            .iter()
            .find(|voice| *voice == "george")
            .or(model.voices.first())
            .cloned()
            .ok_or_else(|| ApiError::bad_request(format!("{} lists no voices.", model.name))),
    }
}

/// The listed model `id`, or why it cannot be picked in words the owner can act on.
fn pickable<'a>(
    choices: &'a [VoiceModelChoice],
    id: &str,
) -> Result<&'a VoiceModelChoice, ApiError> {
    let Some(model) = choices.iter().find(|model| model.id == id) else {
        return Err(ApiError::bad_request(format!(
            "No voice model \"{id}\" is listed."
        )));
    };
    let name = &model.name;

    match model.blocked {
        None => Ok(model),
        Some(VoiceModelBlock::Key) => Err(ApiError::bad_request(format!(
            "{name} needs its provider connected in Settings > Models first."
        ))),
        Some(VoiceModelBlock::Privacy | VoiceModelBlock::Unknown) => Err(ApiError::bad_request(
            format!("{name} is blocked by the privacy settings of your OpenRouter account."),
        )),
    }
}

fn name_of(choices: &[VoiceModelChoice], id: &str) -> String {
    choices
        .iter()
        .find(|model| model.id == id)
        .map_or_else(|| id.to_owned(), |model| model.name.clone())
}

#[cfg(test)]
#[path = "../tests/app_voice_models.rs"]
mod tests;
