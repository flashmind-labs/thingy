//! Live transcription; `RealtimeStt` is the provider seam, `Unavailable` without one.

use futures::future::BoxFuture;
use std::time::Duration;
use thingy_proto::TRANSCRIBE_RATE;
use thiserror::Error;
use tokio::sync::mpsc::{Receiver, Sender};
use whatlang::{Lang, Script};

mod elevenlabs;
mod mistral;
mod recorded;

pub use elevenlabs::{ElevenLabsStt, SILENCE_SECS as ELEVENLABS_SILENCE_SECS};
pub use mistral::MistralStt;
pub use recorded::RecordedStt;

/// Audio chunks waiting for the provider, a few seconds' worth.
pub const AUDIO_QUEUE: usize = 64;
/// Words waiting for the client.
pub const HEARD_QUEUE: usize = 64;

/// The RMS level of a frame that holds sound, such as speech, rather than
/// a quiet room: about -40 dBFS. A Bluetooth headset can keep speech under
/// -30 dBFS, and a quiet room sits near -60 dBFS.
const LOUD_RMS: f64 = 300.0;
/// The samples whose level is judged together, 20 ms. A chunk from the app
/// holds about 170 ms, and a short word with quiet around it in the same
/// chunk averaged below `LOUD_RMS`, so its words were dropped.
pub const FRAME_SAMPLES: usize = TRANSCRIBE_RATE as usize / 50;
/// What a live transcription heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// More words, to add to what came before.
    Delta(String),
    /// Words that may still change, to show after the others until the next
    /// `Delta`, which settles them, or the next `Partial`, which replaces
    /// them. Starts with a space when it follows words. Only some providers
    /// send it.
    Partial(String),
    /// The audio ended; the whole text.
    Done(String),
}

#[derive(Debug, Error)]
pub enum SttError {
    #[error("live transcription is not set up")]
    Unavailable,
    #[error("live transcription is busy")]
    Busy,
    #[error("the transcription provider failed")]
    Provider,
}

/// The languages the user speaks, in the order they picked them or their
/// memory names them. Empty when neither says, which leaves the provider to tell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Languages(Vec<Lang>);

/// The languages a user may pick to speak to Thingy, in the order Settings
/// shows them.
pub const SPEAKING_CHOICES: &[Lang] = &[
    Lang::Eng,
    Lang::Spa,
    Lang::Cat,
    Lang::Nld,
    Lang::Fra,
    Lang::Deu,
    Lang::Ita,
    Lang::Por,
    Lang::Pol,
    Lang::Swe,
    Lang::Dan,
    Lang::Fin,
    Lang::Ces,
    Lang::Ron,
    Lang::Hun,
    Lang::Ell,
    Lang::Tur,
    Lang::Rus,
    Lang::Ukr,
    Lang::Ara,
    Lang::Heb,
    Lang::Hin,
    Lang::Jpn,
    Lang::Kor,
    Lang::Cmn,
];

/// A language code that is not among `SPEAKING_CHOICES`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0} is not a language Thingy can listen for")]
pub struct UnknownLanguage(pub String);

/// Picked codes, such as `eng`, each one of `SPEAKING_CHOICES`; a code
/// picked twice counts once.
impl<S: AsRef<str>> TryFrom<&[S]> for Languages {
    type Error = UnknownLanguage;

    fn try_from(codes: &[S]) -> Result<Self, Self::Error> {
        let mut picked = Vec::with_capacity(codes.len());

        for code in codes {
            let code = code.as_ref();
            let lang = Lang::from_code(code)
                .filter(|lang| SPEAKING_CHOICES.contains(lang))
                .ok_or_else(|| UnknownLanguage(code.to_owned()))?;

            if !picked.contains(&lang) {
                picked.push(lang);
            }
        }

        Ok(Self(picked))
    }
}

/// Their codes, first one first, such as `spa,eng`.
impl std::fmt::Display for Languages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let codes: Vec<&str> = self.0.iter().map(|lang| lang.code()).collect();
        f.write_str(&codes.join(","))
    }
}

impl Languages {
    /// The languages `memory` names, such as "Speaks Spanish and English".
    pub fn named_in(memory: &str) -> Self {
        let memory = memory.to_lowercase();
        let mut named: Vec<(usize, Lang)> = Lang::all()
            .iter()
            .filter_map(|&lang| {
                let name = lang.eng_name().to_lowercase();
                memory
                    .match_indices(&name)
                    .find(|(at, _)| whole_word(&memory, *at, name.len()))
                    .map(|(at, _)| (at, lang))
            })
            .collect();
        named.sort_unstable_by_key(|(at, _)| *at);
        Self(named.into_iter().map(|(_, lang)| lang).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every language, first one first.
    pub fn all(&self) -> &[Lang] {
        &self.0
    }

    /// The language named first.
    pub fn first(&self) -> Option<Lang> {
        self.0.first().copied()
    }

    /// The languages after the first.
    pub fn others(&self) -> &[Lang] {
        self.0.get(1..).unwrap_or_default()
    }

    /// Whether `text` is in a script one of these languages is written in.
    /// True when the languages or the script are unknown.
    pub fn could_write(&self, text: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }

        let Some(script) = whatlang::detect_script(text) else {
            return true;
        };
        let speaks = |langs: &[Lang]| langs.iter().any(|lang| self.0.contains(lang));

        // Kanji alone reads as Mandarin, and Japanese is written with it too.
        match script {
            Script::Mandarin => speaks(&[Lang::Cmn, Lang::Jpn]),
            script => speaks(script.langs()),
        }
    }
}

/// Whether the `len` bytes at `at` in `text` stand as a word of their own.
fn whole_word(text: &str, at: usize, len: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at + len..].chars().next();
    !before.is_some_and(char::is_alphabetic) && !after.is_some_and(char::is_alphabetic)
}

/// Whether `frame`, 16-bit little-endian samples, holds sound rather than a quiet room.
pub fn is_loud(frame: &[[u8; 2]]) -> bool {
    rms(frame) >= LOUD_RMS
}

/// The RMS level of 16-bit little-endian samples.
fn rms(samples: &[[u8; 2]]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum: f64 = samples
        .iter()
        .map(|s| f64::from(i16::from_le_bytes(*s)).powi(2))
        .sum();
    (sum / samples.len() as f64).sqrt()
}

/// One live transcription: send 16 kHz mono 16-bit LE PCM into `audio`, drop it to end.
pub struct Session {
    pub audio: Sender<Vec<u8>>,
    pub heard: Receiver<Result<Heard, SttError>>,
}

/// Something that transcribes speech live.
pub trait RealtimeStt: Send + Sync {
    fn open(&self) -> BoxFuture<'_, Result<Session, SttError>>;

    /// `open` for an app that sends what was said after `pause` of quiet,
    /// so words should settle before then, and for someone who speaks
    /// `languages`, which a provider may take as a hint. Most providers
    /// cannot tell.
    fn open_for(
        &self,
        pause: Option<Duration>,
        languages: Languages,
    ) -> BoxFuture<'_, Result<Session, SttError>> {
        let _ = (pause, languages);
        self.open()
    }

    /// Whether it can transcribe at all.
    fn available(&self) -> bool {
        true
    }
}

/// No live transcription: the server has no provider for it.
pub struct Unavailable;

impl RealtimeStt for Unavailable {
    fn open(&self) -> BoxFuture<'_, Result<Session, SttError>> {
        Box::pin(async { Err(SttError::Unavailable) })
    }

    fn available(&self) -> bool {
        false
    }
}

#[cfg(test)]
pub mod fake {
    //! A test transcriber that hears each chunk as "word".

    use super::{AUDIO_QUEUE, HEARD_QUEUE, Heard, RealtimeStt, Session, SttError};
    use futures::future::BoxFuture;
    use tokio::sync::mpsc;

    pub struct Words;

    impl RealtimeStt for Words {
        fn open(&self) -> BoxFuture<'_, Result<Session, SttError>> {
            Box::pin(async {
                let (audio, mut chunks) = mpsc::channel::<Vec<u8>>(AUDIO_QUEUE);
                let (said, heard) = mpsc::channel(HEARD_QUEUE);
                tokio::spawn(async move {
                    let mut all = Vec::new();

                    while let Some(chunk) = chunks.recv().await {
                        if chunk.is_empty() {
                            continue;
                        }

                        let word = if all.is_empty() { "word" } else { " word" };
                        all.push("word");

                        if said.send(Ok(Heard::Delta(word.into()))).await.is_err() {
                            return;
                        }
                    }
                    // Nobody may be left to read the end; then it is not needed.
                    let _ = said.send(Ok(Heard::Done(all.join(" ")))).await;
                });
                Ok(Session { audio, heard })
            })
        }
    }
}

#[cfg(test)]
#[path = "../../tests/voice_stt.rs"]
mod tests;
