//! ElevenLabs' Scribe on whole recordings: what was said, when, and by whom.
//! It goes to ElevenLabs with the server's key, or else through OpenRouter,
//! which takes smaller files and gives up sooner.

use super::speech::VoiceError;
use reqwest::{
    Client,
    multipart::{Form, Part},
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};
use thingy_proto::{MeetingLine, MeetingName};

/// How long Scribe may take over a recording of hours.
const HEARING: Duration = Duration::from_secs(20 * 60);
/// The quiet between two words that ends a phrase, in seconds.
const PHRASE_GAP: f64 = 0.8;
/// The quiet between two phrases of one speaker that starts a new line.
const LINE_GAP: f64 = 3.0;
/// How far apart, in seconds, the same words may be on both tracks and still
/// be one sound: the call plays them a moment after they are recorded.
const ECHO_SLACK: f64 = 1.5;
/// The share of a phrase's words the call has too for it to be the call's.
const ECHO_SHARE: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    ElevenLabs,
    OpenRouter,
}

/// Transcribes recordings with one key.
pub struct Scribe {
    route: Route,
    key: SecretString,
    /// Where the API is, without a slash at the end.
    api: String,
    client: Client,
}

/// A word, or the space between two, as the provider heard it.
#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    start: f64,
    end: f64,
    speaker: Option<String>,
}

/// Words one speaker said with no pause between them.
#[derive(Debug, Clone, PartialEq)]
struct Phrase {
    speaker: Option<String>,
    text: String,
    start: f64,
    end: f64,
}

/// All a provider heard in one recording.
#[derive(Default)]
struct Heard {
    text: String,
    words: Vec<Word>,
    /// Names for the speakers the conversation gave away, by the provider's id.
    names: HashMap<String, String>,
}

/// A meeting as one conversation.
pub struct Conversation {
    pub lines: Vec<MeetingLine>,
    pub names: Vec<MeetingName>,
}

#[derive(Deserialize)]
struct ElevenLabsHeard {
    #[serde(default)]
    text: String,
    #[serde(default)]
    words: Vec<ElevenLabsWord>,
    speaker_names: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct ElevenLabsWord {
    #[serde(default)]
    text: String,
    #[serde(rename = "type", default)]
    kind: String,
    start: Option<f64>,
    end: Option<f64>,
    speaker_id: Option<String>,
}

#[derive(Deserialize)]
struct OpenRouterHeard {
    #[serde(default)]
    text: String,
    #[serde(default)]
    words: Vec<OpenRouterWord>,
}

#[derive(Deserialize)]
struct OpenRouterWord {
    #[serde(default)]
    word: String,
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    speaker: Option<i64>,
}

impl Scribe {
    /// Through ElevenLabs at `api`.
    pub fn new(key: SecretString, api: &str) -> Result<Self, reqwest::Error> {
        Self::on(Route::ElevenLabs, key, api)
    }

    /// Through OpenRouter at `api`.
    pub fn through_openrouter(key: SecretString, api: &str) -> Result<Self, reqwest::Error> {
        Self::on(Route::OpenRouter, key, api)
    }

    fn on(route: Route, key: SecretString, api: &str) -> Result<Self, reqwest::Error> {
        Ok(Self {
            route,
            key,
            api: api.trim_end_matches('/').to_owned(),
            client: thingy_proto::https::client().timeout(HEARING).build()?,
        })
    }

    /// All that was said in `audio`, of type `mime`.
    pub async fn text(&self, audio: Vec<u8>, mime: &str) -> Result<String, VoiceError> {
        Ok(self.hear(audio, mime, false).await?.text)
    }

    /// The meeting on two recordings that started together: `mine`, the
    /// user's microphone, and `theirs`, what the call played. Speaker 0 is
    /// the user; the others count from 1 as they first speak.
    pub async fn meeting(
        &self,
        mine: Vec<u8>,
        theirs: Vec<u8>,
        mime: &str,
    ) -> Result<Conversation, VoiceError> {
        let (mine, theirs) = tokio::try_join!(self.side(mine, mime), self.side(theirs, mime))?;
        Ok(conversation(&mine.words, &theirs))
    }

    async fn side(&self, audio: Vec<u8>, mime: &str) -> Result<Heard, VoiceError> {
        if audio.is_empty() {
            return Ok(Heard::default());
        }

        self.hear(audio, mime, true).await
    }

    async fn hear(&self, audio: Vec<u8>, mime: &str, speakers: bool) -> Result<Heard, VoiceError> {
        let file = Part::bytes(audio)
            .file_name(match mime {
                "audio/mp4" | "audio/m4a" => "recording.m4a",
                "audio/wav" | "audio/x-wav" => "recording.wav",
                "audio/mpeg" => "recording.mp3",
                "audio/ogg" => "recording.ogg",
                "audio/webm" => "recording.webm",
                "audio/flac" => "recording.flac",
                _ => "recording",
            })
            .mime_str(mime)
            .map_err(|_| VoiceError::BadAudio)?;
        let form = Form::new().part("file", file);
        let request = match self.route {
            Route::ElevenLabs => self
                .client
                .post(format!("{}/v1/speech-to-text", self.api))
                .header("xi-api-key", self.key.expose_secret())
                .multipart(
                    form.text("model_id", "scribe_v3")
                        .text("timestamps_granularity", "word")
                        .text("tag_audio_events", "false")
                        .text("diarize", speakers.to_string())
                        .text("infer_speaker_names", speakers.to_string()),
                ),
            Route::OpenRouter => self
                .client
                .post(format!("{}/api/v1/audio/transcriptions", self.api))
                .bearer_auth(self.key.expose_secret())
                .multipart(
                    form.text("model", "elevenlabs/scribe-v3")
                        .text("response_format", "verbose_json")
                        .text("timestamp_granularities[]", "word")
                        .text("diarize", speakers.to_string()),
                ),
        };
        let response = request.send().await.map_err(|error| {
            log::warn!("scribe did not answer: {}", error.without_url());
            VoiceError::Provider
        })?;
        let status = response.status();

        if !status.is_success() {
            // The body can repeat the request, so only the status is logged.
            log::warn!("scribe refused a recording; status={status}");
            return Err(VoiceError::Provider);
        }

        let unread = |error: reqwest::Error| {
            log::warn!("scribe's answer was not read: {}", error.without_url());
            VoiceError::Provider
        };

        Ok(match self.route {
            Route::ElevenLabs => {
                let heard: ElevenLabsHeard = response.json().await.map_err(unread)?;
                Heard {
                    text: heard.text,
                    words: spaced(heard.words),
                    names: heard.speaker_names.unwrap_or_default(),
                }
            }
            Route::OpenRouter => {
                let heard: OpenRouterHeard = response.json().await.map_err(unread)?;
                let words = heard
                    .words
                    .into_iter()
                    .map(|word| Word {
                        text: format!("{} ", word.word.trim()),
                        start: word.start,
                        end: word.end,
                        speaker: word.speaker.map(|speaker| speaker.to_string()),
                    })
                    .collect();
                Heard {
                    text: heard.text,
                    words,
                    names: HashMap::new(),
                }
            }
        })
    }
}

/// ElevenLabs' words, each with the space that follows it, as some languages
/// have none.
fn spaced(heard: Vec<ElevenLabsWord>) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::with_capacity(heard.len());

    for word in heard {
        match (word.kind.as_str(), words.last_mut()) {
            ("spacing", Some(last)) => last.text.push_str(&word.text),
            ("spacing" | "audio_event", _) => {}
            _ => {
                let start = word.start.unwrap_or_default();
                words.push(Word {
                    text: word.text,
                    start,
                    end: word.end.unwrap_or(start),
                    speaker: word.speaker_id,
                });
            }
        }
    }

    words
}

fn phrases(words: &[Word]) -> Vec<Phrase> {
    let mut phrases: Vec<Phrase> = Vec::new();

    for word in words {
        match phrases.last_mut() {
            Some(last) if last.speaker == word.speaker && word.start - last.end < PHRASE_GAP => {
                last.text.push_str(&word.text);
                last.end = word.end;
            }
            _ => phrases.push(Phrase {
                speaker: word.speaker.clone(),
                text: word.text.clone(),
                start: word.start,
                end: word.end,
            }),
        }
    }

    phrases
}

/// `text`'s words to compare: lowercase, letters and digits only.
fn plain(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
}

/// Whether `phrase`, from the microphone, is the call heard through the
/// speakers: most of its words were on the call at that moment.
fn is_echo(phrase: &Phrase, theirs: &[Word]) -> bool {
    let then: BTreeSet<String> = theirs
        .iter()
        .filter(|word| {
            word.end >= phrase.start - ECHO_SLACK && word.start <= phrase.end + ECHO_SLACK
        })
        .flat_map(|word| plain(&word.text).collect::<Vec<_>>())
        .collect();
    let said: Vec<String> = plain(&phrase.text).collect();
    let same = said.iter().filter(|word| then.contains(*word)).count();
    !said.is_empty() && same as f64 / said.len() as f64 >= ECHO_SHARE
}

/// Both tracks as one conversation, in the order it was said.
fn conversation(mine: &[Word], theirs: &Heard) -> Conversation {
    let mut said: Vec<(u32, Phrase)> = phrases(mine)
        .into_iter()
        .filter(|phrase| !is_echo(phrase, &theirs.words))
        .map(|phrase| (0, phrase))
        .collect();
    let mut speakers: HashMap<Option<String>, u32> = HashMap::new();

    for phrase in phrases(&theirs.words) {
        let next = u32::try_from(speakers.len()).unwrap_or(u32::MAX - 1) + 1;
        let speaker = *speakers.entry(phrase.speaker.clone()).or_insert(next);
        said.push((speaker, phrase));
    }

    said.sort_by(|(_, a), (_, b)| a.start.total_cmp(&b.start));
    let mut lines: Vec<MeetingLine> = Vec::new();
    let mut ended = 0.0;

    for (speaker, phrase) in said {
        let text = phrase.text.trim();

        if text.is_empty() {
            continue;
        }

        match lines.last_mut() {
            Some(last) if last.speaker == speaker && phrase.start - ended < LINE_GAP => {
                last.text.push(' ');
                last.text.push_str(text);
            }
            _ => lines.push(MeetingLine {
                speaker,
                start_ms: (phrase.start.max(0.0) * 1000.0) as u64,
                text: text.to_owned(),
            }),
        }
        ended = phrase.end;
    }

    let mut names: Vec<MeetingName> = speakers
        .into_iter()
        .filter_map(|(id, speaker)| {
            let name = theirs.names.get(id.as_deref()?)?.clone();
            Some(MeetingName { speaker, name })
        })
        .collect();
    names.sort_by_key(|name| name.speaker);

    Conversation { lines, names }
}
