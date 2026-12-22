//! Voice notes: notices spoken and spoken replies transcribed. Keys and upstream bodies never reach clients.

use crate::{
    memory::starters::Generator,
    protocol::{MAX_VOICE, Upload, VOICE_TYPES},
};
use flashmind::types::{
    AliasedModel, AudioFormat, LlmProvider, Model, Provider, ReasoningLevel, StreamEvent,
    SttRequest, TtsRequest,
};
use futures::StreamExt;
use serde::Deserialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};
use thiserror::Error;
use tokio::{sync::Semaphore, time::timeout};

/// Speech and transcription calls the whole server makes at once.
pub(super) const MAX_CALLS: usize = 8;

/// How long a call waits for a free slot.
pub(super) const QUEUE_WAIT: Duration = Duration::from_secs(10);

/// How long the provider may take to speak a note or transcribe a reply.
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the rewrite may take before the plain text is spoken.
pub(super) const REWRITE_TIMEOUT: Duration = Duration::from_secs(12);

/// Calls one user may make within `RATE_WINDOW`.
pub(super) const RATE_CALLS: usize = 40;

/// Live lines one user may speak within `RATE_WINDOW`; cached lines are free.
pub(super) const LIVE_CALLS: usize = 400;

/// Lines kept spoken, so a repeated one costs nothing.
pub(super) const CACHE_LINES: usize = 256;

/// Most audio the cache holds in all.
pub(super) const CACHE_BYTES: usize = 32 * 1024 * 1024;

pub(super) const RATE_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Longest audio a note may come back as, so the reply fits a frame.
pub(super) const MAX_SPEECH: usize = 4 * 1024 * 1024;

/// Most of a notice the rewrite reads, in characters.
pub(super) const MAX_INPUT_CHARS: usize = 4000;

/// Longest text spoken, in characters: about half a minute.
pub(super) const MAX_SPOKEN_CHARS: usize = 500;

pub(super) const REWRITE: &str = "You turn a message from Thingy, a personal assistant, into a short voice note \
that Thingy speaks to the user. Write one to three short sentences of plain spoken text: no markdown, \
lists, emoji, links or URLs. Say numbers, times, dates and amounts the way a person says them aloud. \
Keep the names and the one thing the user may want to act on, and drop details a listener cannot use. \
When the message asks the user something or offers to do something, end with that question. \
Write in the language of the message, and answer with the voice note only.";

/// George, one of the voices every ElevenLabs account has.
pub(crate) const GEORGE: &str = "JBFqnCBsd6RMkjVDRZzb";

/// The models voice notes use, from the server config's `[voice]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VoiceConfig {
    /// Speaks notes, such as `openrouter:elevenlabs/eleven-v4-turbo`.
    /// Read with `voice` through `VoiceConfig::speech`.
    pub speech_model: Option<Model>,
    /// One of the speech model's voices.
    pub voice: Option<String>,
    /// Transcribes replies when the server has no `mistral_key`.
    pub transcription_model: Model,
    /// Mistral's model for replies, used instead with `mistral_key`.
    pub mistral_transcription_model: String,
    /// Mistral's realtime model for live words, used with `mistral_key`.
    pub realtime_model: String,
    /// ElevenLabs' realtime model for live words, used with `elevenlabs_key`.
    pub elevenlabs_realtime_model: String,
    /// Seconds of quiet after which ElevenLabs settles the words said, from
    /// 0.3 to 3.
    pub elevenlabs_silence_secs: f64,
    /// ElevenLabs' model that speaks notes and live lines with
    /// `elevenlabs_key`, in place of `speech_model`.
    pub elevenlabs_speech_model: String,
    /// The ElevenLabs voice id it speaks with.
    pub elevenlabs_voice: String,
    /// The model spoken turns (live mode and voice drive) run on, whatever
    /// model the user picked, so they answer fast.
    pub turn_model: Model,
    /// How long spoken turns think.
    pub turn_thinking: ReasoningLevel,
    /// How long live mode's planner thinks before each reply. Off by
    /// default: thinking more than doubles the wait for its first line.
    pub planner_thinking: ReasoningLevel,
    /// Whether live mode's requests from a linked Mac go to the planner,
    /// which drives the Mac line by line on `turn_model`, before the full
    /// assistant.
    pub planner: bool,
    /// The small fast model the planner asks first for a request one step
    /// does, such as clicking one element, with no screenshot. Off when
    /// `fast_pick` is false.
    pub pick_model: Model,
    /// The providers `pick_model` goes to, fastest first.
    pub pick_providers: Vec<String>,
    pub fast_pick: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            speech_model: None,
            voice: None,
            transcription_model: openrouter("elevenlabs/scribe-v3"),
            mistral_transcription_model: "voxtral-mini-transcribe-3-0".to_owned(),
            realtime_model: "voxtral-mini-transcribe-realtime-3-0".to_owned(),
            elevenlabs_realtime_model: "scribe_v3_live".to_owned(),
            elevenlabs_silence_secs: super::stt::ELEVENLABS_SILENCE_SECS,
            elevenlabs_speech_model: "eleven_v4_turbo".to_owned(),
            elevenlabs_voice: GEORGE.to_owned(),
            turn_model: openrouter("deepseek/deepseek-v4.1-flash-1214"),
            turn_thinking: ReasoningLevel::Low,
            planner_thinking: ReasoningLevel::Off,
            planner: true,
            // Picks right on recorded screens in about 0.4 s, at about a
            // tenth of a cent each.
            pick_model: openrouter("openai/gpt-oss-120b"),
            pick_providers: vec!["Cerebras".to_owned(), "Groq".to_owned()],
            fast_pick: true,
        }
    }
}

/// The model a config that only names a `voice` was written for, and the
/// voice for one that only names a `speech_model`, from before Eleven v4 Turbo.
const EARLIER_SPEECH_MODEL: &str = "x-ai/grok-voice-tts-1.0";
const EARLIER_VOICE: &str = "rex";

impl VoiceConfig {
    /// The OpenRouter model that speaks, and its voice. A config that names
    /// only one of them keeps the other it had before the default changed.
    pub fn speech(&self) -> SpeechPick {
        let (model, voice) = match (&self.speech_model, &self.voice) {
            (Some(model), Some(voice)) => (model.capability_name(), voice.as_str()),
            (Some(model), None) => (model.capability_name(), EARLIER_VOICE),
            (None, Some(voice)) => (EARLIER_SPEECH_MODEL, voice.as_str()),
            (None, None) => ("elevenlabs/eleven-v4-turbo", "george"),
        };

        SpeechPick {
            model: model.to_owned(),
            voice: voice.to_owned(),
        }
    }
}

pub(super) fn openrouter(name: &str) -> Model {
    Model {
        provider: Provider::OpenRouter,
        model: AliasedModel {
            name: name.to_owned(),
            real_name: None,
        },
    }
}

/// Why a voice call failed. Only the kind reaches the client.
#[derive(Debug, Error)]
pub enum VoiceError {
    #[error("too many voice notes, try again in a few minutes")]
    RateLimited,
    #[error("voice notes are busy")]
    Busy,
    #[error("the recording is not audio Thingy can read")]
    BadAudio,
    #[error("nothing was heard in the recording")]
    Silent,
    #[error("the voice provider failed")]
    Provider,
}

/// A speech model the owner picked, an OpenRouter id, and one of its voices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechPick {
    pub model: String,
    pub voice: String,
}

/// The models the owner picked to speak and to transcribe recordings.
#[derive(Debug, Default)]
struct VoicePicks {
    speech: Option<SpeechPick>,
    recordings: Option<String>,
}

/// What speaks now.
struct Speaking {
    provider: Arc<dyn LlmProvider>,
    model: String,
    voice: String,
}

/// Speaks and transcribes through the provider, a bounded number of calls at a time.
pub struct Voice {
    pub(super) provider: Arc<dyn LlmProvider>,
    /// Mistral, which transcribes in place of `provider` when set.
    pub(super) mistral: RwLock<Option<Arc<dyn LlmProvider>>>,
    /// ElevenLabs, which speaks in place of `provider` when set.
    pub(super) speaker: RwLock<Option<Arc<dyn LlmProvider>>>,
    pub(super) config: VoiceConfig,
    /// The owner's picks, over every model the config names.
    picks: RwLock<VoicePicks>,
    pub(super) permits: Semaphore,
    /// When each user's recent calls were made, oldest first.
    pub(super) calls: Mutex<HashMap<String, VecDeque<Instant>>>,
    /// The same for live mode's lines.
    pub(super) live_calls: Mutex<HashMap<String, VecDeque<Instant>>>,
    /// Live mode's lines, spoken before.
    pub(super) said: Mutex<Said>,
}

/// Spoken lines by their text, oldest first out.
#[derive(Default)]
pub(super) struct Said {
    pub(super) audio: HashMap<String, Arc<Vec<u8>>>,
    pub(super) order: VecDeque<String>,
    pub(super) bytes: usize,
}

impl Said {
    pub(super) fn get(&self, text: &str) -> Option<Arc<Vec<u8>>> {
        self.audio.get(text).cloned()
    }

    pub(super) fn put(&mut self, text: &str, audio: Arc<Vec<u8>>) {
        if self.audio.contains_key(text) || audio.len() > CACHE_BYTES {
            return;
        }

        self.bytes += audio.len();
        self.audio.insert(text.to_owned(), audio);
        self.order.push_back(text.to_owned());

        while self.order.len() > CACHE_LINES || self.bytes > CACHE_BYTES {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.audio.remove(&old) {
                self.bytes -= gone.len();
            }
        }
    }
}

impl Voice {
    pub fn new(
        provider: Arc<dyn LlmProvider>,
        mistral: Option<Arc<dyn LlmProvider>>,
        config: VoiceConfig,
    ) -> Self {
        Self {
            provider,
            mistral: RwLock::new(mistral),
            speaker: RwLock::new(None),
            config,
            picks: RwLock::default(),
            permits: Semaphore::new(MAX_CALLS),
            calls: Mutex::default(),
            live_calls: Mutex::default(),
            said: Mutex::default(),
        }
    }

    /// Speaks through ElevenLabs, with `elevenlabs_speech_model` and
    /// `elevenlabs_voice`, instead of the provider's `speech_model`.
    pub fn speaking_with(self, elevenlabs: Arc<dyn LlmProvider>) -> Self {
        self.set_speaker(Some(elevenlabs));
        self
    }

    /// Hot-swaps the ElevenLabs speaker provider at runtime.
    pub fn set_speaker(&self, speaker: Option<Arc<dyn LlmProvider>>) {
        *self.speaker.write().unwrap_or_else(PoisonError::into_inner) = speaker;
    }

    /// Hot-swaps the Mistral transcription provider at runtime.
    pub fn set_mistral(&self, mistral: Option<Arc<dyn LlmProvider>>) {
        *self.mistral.write().unwrap_or_else(PoisonError::into_inner) = mistral;
    }

    /// Speaks with `pick` through OpenRouter, whatever keys the server has.
    pub fn set_speech_pick(&self, pick: Option<SpeechPick>) {
        self.picks
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .speech = pick;
    }

    pub fn speech_pick(&self) -> Option<SpeechPick> {
        self.picks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .speech
            .clone()
    }

    /// Whether ElevenLabs speaks with the server's own key when nothing is picked.
    pub fn has_speaker(&self) -> bool {
        self.speaker
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Transcribes recordings with `model`, an OpenRouter id, whatever keys the server has.
    pub fn set_recordings_pick(&self, model: Option<String>) {
        self.picks
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .recordings = model;
    }

    pub fn config(&self) -> &VoiceConfig {
        &self.config
    }

    /// `text` spoken, as MP3.
    pub async fn speak(&self, user: &str, text: &str) -> Result<Vec<u8>, VoiceError> {
        count(&self.calls, user, RATE_CALLS)?;
        self.synthesize(self.speaking(), text).await
    }

    /// A live mode line as MP3; cached lines count against nothing.
    pub async fn say(&self, user: &str, text: &str) -> Result<Arc<Vec<u8>>, VoiceError> {
        let speaking = self.speaking();
        // The same words in another voice are another line.
        let line = format!("{}\n{}\n{text}", speaking.model, speaking.voice);
        let cached = self
            .said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&line);
        if let Some(audio) = cached {
            return Ok(audio);
        }

        count(&self.live_calls, user, LIVE_CALLS)?;
        let audio = Arc::new(self.synthesize(speaking, text).await?);
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put(&line, audio.clone());
        Ok(audio)
    }

    /// The owner's pick, else ElevenLabs with the server's key, else the config's model.
    fn speaking(&self) -> Speaking {
        if let Some(pick) = self.speech_pick() {
            return Speaking {
                provider: self.provider.clone(),
                model: pick.model,
                voice: pick.voice,
            };
        }

        let speaker = self
            .speaker
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        match speaker {
            Some(provider) => Speaking {
                provider,
                model: self.config.elevenlabs_speech_model.clone(),
                voice: self.config.elevenlabs_voice.clone(),
            },
            None => {
                let SpeechPick { model, voice } = self.config.speech();
                Speaking {
                    provider: self.provider.clone(),
                    model,
                    voice,
                }
            }
        }
    }

    async fn synthesize(&self, speaking: Speaking, text: &str) -> Result<Vec<u8>, VoiceError> {
        let Speaking {
            provider,
            model,
            voice,
        } = speaking;
        let request = TtsRequest {
            model,
            input: text.to_owned(),
            voice,
            response_format: AudioFormat::Mp3,
        };
        let _permit = self.permit().await?;
        let mut stream = provider.text_to_speech(request);
        let mut audio = Vec::new();
        let read = async {
            while let Some(event) = stream.next().await {
                match event {
                    Ok(StreamEvent::AudioDelta { data, .. }) => {
                        audio.extend_from_slice(&data);

                        if audio.len() > MAX_SPEECH {
                            log::warn!("speech ran past {MAX_SPEECH} bytes");
                            return Err(VoiceError::Provider);
                        }
                    }
                    Ok(StreamEvent::Finished(_)) => break,
                    Ok(_) => {}
                    Err(error) => return Err(provider_failed("speech", &error)),
                }
            }

            Ok(())
        };

        match timeout(CALL_TIMEOUT, read).await {
            Ok(result) => result?,
            Err(_) => {
                log::warn!("speech timed out");
                return Err(VoiceError::Provider);
            }
        }

        if audio.is_empty() {
            log::warn!("speech came back empty");
            return Err(VoiceError::Provider);
        }

        Ok(audio)
    }

    /// What was said in `audio`.
    pub async fn transcribe(&self, user: &str, audio: &Upload) -> Result<String, VoiceError> {
        let media_type = voice_type(audio)?;
        count(&self.calls, user, RATE_CALLS)?;
        let picked = self
            .picks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .recordings
            .clone();
        let mistral = self
            .mistral
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let (provider, model) = match (picked, mistral) {
            (Some(model), _) => (self.provider.clone(), model),
            (None, Some(mistral)) => (mistral, self.config.mistral_transcription_model.clone()),
            (None, None) => (
                self.provider.clone(),
                self.config.transcription_model.capability_name().to_owned(),
            ),
        };
        let request = SttRequest {
            model,
            audio: audio.data.clone(),
            media_type: media_type.to_owned(),
            language: None,
        };
        self.recognize(provider.as_ref(), request).await
    }

    /// What was said in `wav`, a phrase of a dictation, as `model` on OpenRouter hears it.
    /// Dictation has its own limits, so it counts against none here.
    pub async fn hear(
        &self,
        model: &str,
        wav: Vec<u8>,
        language: Option<&str>,
    ) -> Result<String, VoiceError> {
        let request = SttRequest {
            model: model.to_owned(),
            audio: wav,
            media_type: "audio/wav".to_owned(),
            language: language.map(str::to_owned),
        };
        self.recognize(self.provider.as_ref(), request).await
    }

    async fn recognize(
        &self,
        provider: &dyn LlmProvider,
        request: SttRequest,
    ) -> Result<String, VoiceError> {
        let _permit = self.permit().await?;
        let mut stream = provider.transcribe(request);
        let mut text = String::new();
        let read = async {
            while let Some(event) = stream.next().await {
                match event {
                    Ok(StreamEvent::ContentDelta(delta)) => text.push_str(&delta),
                    Ok(StreamEvent::Finished(_)) => break,
                    Ok(_) => {}
                    Err(error) => return Err(provider_failed("transcription", &error)),
                }
            }

            Ok(())
        };

        match timeout(CALL_TIMEOUT, read).await {
            Ok(result) => result?,
            Err(_) => {
                log::warn!("transcription timed out");
                return Err(VoiceError::Provider);
            }
        }

        let text = text.trim();

        if text.is_empty() {
            return Err(VoiceError::Silent);
        }

        Ok(text.to_owned())
    }

    pub(super) async fn permit(&self) -> Result<tokio::sync::SemaphorePermit<'_>, VoiceError> {
        match timeout(QUEUE_WAIT, self.permits.acquire()).await {
            Ok(Ok(permit)) => Ok(permit),
            _ => Err(VoiceError::Busy),
        }
    }
}

/// Counts a call against `user`, refusing one past `limit` within `RATE_WINDOW`.
pub(super) fn count(
    calls: &Mutex<HashMap<String, VecDeque<Instant>>>,
    user: &str,
    limit: usize,
) -> Result<(), VoiceError> {
    let mut calls = calls.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    // Users whose calls all aged out are dropped, so the map stays small.
    calls.retain(|_, times| {
        while times
            .front()
            .is_some_and(|at| now.duration_since(*at) >= RATE_WINDOW)
        {
            times.pop_front();
        }

        !times.is_empty()
    });
    let times = calls.entry(user.to_owned()).or_default();

    if times.len() >= limit {
        return Err(VoiceError::RateLimited);
    }

    times.push_back(now);
    Ok(())
}

/// Logs a provider failure without its body, which can echo the request.
pub(super) fn provider_failed(what: &str, error: &anyhow::Error) -> VoiceError {
    let status = error
        .to_string()
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(status, _)| status.to_owned())
        .unwrap_or_default();
    log::warn!("{what} failed; status={status}");
    VoiceError::Provider
}

/// The upload type for `audio`, with aliases normalized; `BadAudio` when empty, too big or unknown.
pub(super) fn voice_type(audio: &Upload) -> Result<&'static str, VoiceError> {
    if audio.data.is_empty() || audio.data.len() > MAX_VOICE {
        return Err(VoiceError::BadAudio);
    }

    let mime = audio
        .mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let known = VOICE_TYPES
        .iter()
        .find(|known| **known == mime)
        .ok_or(VoiceError::BadAudio)?;
    Ok(match *known {
        "audio/x-wav" => "audio/wav",
        "audio/m4a" => "audio/mp4",
        other => other,
    })
}

/// The model's listening rewrite of a notice, or the notice made plain on failure.
pub async fn spoken_text(generator: &Generator<'_>, title: &str, body: &str) -> String {
    let message = cut(&plain(body), MAX_INPUT_CHARS);
    let prompt = if title.trim().is_empty() {
        format!("Message:\n{message}")
    } else {
        format!("Title: {}\nMessage:\n{message}", title.trim())
    };
    let rewrite = timeout(REWRITE_TIMEOUT, generator.text_up_to(REWRITE, prompt, 600)).await;
    let spoken = match rewrite {
        Ok(Ok(text)) => plain(&text),
        Ok(Err(error)) => {
            log::info!("rewriting a voice note failed: {error}");
            String::new()
        }
        Err(_) => {
            log::info!("rewriting a voice note timed out");
            String::new()
        }
    };
    let spoken = if spoken.is_empty() {
        fallback(title, body)
    } else {
        spoken
    };
    cut(&spoken, MAX_SPOKEN_CHARS)
}

/// A notice spoken as it is, made plain, for when the rewrite fails.
pub(super) fn fallback(title: &str, body: &str) -> String {
    let body = plain(body);
    let title = plain(title);

    match (title.is_empty(), body.is_empty()) {
        (_, true) => title,
        (true, false) => body,
        (false, false) => {
            let stop = if title.ends_with(['.', '!', '?']) {
                ""
            } else {
                "."
            };
            format!("{title}{stop} {body}")
        }
    }
}

/// Text without markdown marks, links and line breaks.
pub(super) fn plain(text: &str) -> String {
    let mut out = Vec::new();

    for word in text.split_whitespace() {
        // A markdown link keeps its words: [the invoice](https://...).
        let word = match word.find("](") {
            Some(at) => &word[..at],
            None => word,
        };
        let bare = word.trim_matches(|c: char| "([<\"'".contains(c));

        if bare.starts_with("http://") || bare.starts_with("https://") || bare.starts_with("www.") {
            continue;
        }

        let word: String = word
            .chars()
            .filter(|c| !matches!(c, '*' | '_' | '`' | '#' | '[' | ']' | '>' | '|' | '~'))
            .collect();
        if !word.is_empty() && word != "-" {
            out.push(word);
        }
    }

    out.join(" ")
}

/// `text` cut to `max` characters, at a sentence end in the last third when there is one.
pub(super) fn cut(text: &str, max: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text.to_owned();
    };
    let head = &text[..end];

    match head.rfind(['.', '!', '?']) {
        Some(stop) if stop >= head.len() * 2 / 3 => head[..=stop].to_owned(),
        _ => format!("{}...", head.trim_end()),
    }
}

#[cfg(test)]
#[path = "../tests/voice_speech.rs"]
mod tests;
