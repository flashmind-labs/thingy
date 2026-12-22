//! Dictation through a model that only takes recordings: the speech is cut
//! into phrases where the user pauses, and each one is transcribed on its own.

use super::{
    AUDIO_QUEUE, FRAME_SAMPLES, HEARD_QUEUE, Heard, Languages, RealtimeStt, Session, SttError,
    is_loud,
};
use crate::voice::{Voice, VoiceError};
use futures::future::BoxFuture;
use std::{collections::VecDeque, future::pending, sync::Arc, time::Duration};
use thingy_proto::TRANSCRIBE_RATE;
use tokio::sync::mpsc::{self, Receiver, Sender};
use whatlang::Lang;

/// Bytes in a second of 16-bit mono sound.
const SECOND: usize = TRANSCRIBE_RATE as usize * 2;
const FRAME_BYTES: usize = FRAME_SAMPLES * 2;
/// The quiet that ends a phrase, unless the app sends after its own pause.
const PAUSE: Duration = Duration::from_millis(700);
/// How much sooner than the app's pause a phrase ends, for its words to
/// arrive before the app sends, and the least quiet that ends one.
const AHEAD: Duration = Duration::from_millis(300);
const MIN_PAUSE: Duration = Duration::from_millis(300);
/// From this length on, a breath ends a phrase.
const LONG_PHRASE: usize = 20 * SECOND;
const BREATH: usize = SECOND / 5;
/// The longest a phrase gets, for someone who never pauses.
const MAX_PHRASE: usize = 40 * SECOND;
/// The quiet kept before the first sound, so its start is not clipped.
const LEAD_IN: usize = SECOND * 3 / 10;
/// The least sound a phrase holds; less is a click, which models hear words in.
const MIN_SOUND: usize = SECOND / 10;

/// Transcribes with `model`, an OpenRouter id, one phrase at a time.
pub struct RecordedStt {
    voice: Arc<Voice>,
    model: String,
}

impl RecordedStt {
    pub fn new(voice: Arc<Voice>, model: String) -> Self {
        Self { voice, model }
    }
}

impl RealtimeStt for RecordedStt {
    fn open(&self) -> BoxFuture<'_, Result<Session, SttError>> {
        self.open_for(None, Languages::default())
    }

    fn open_for(
        &self,
        pause: Option<Duration>,
        languages: Languages,
    ) -> BoxFuture<'_, Result<Session, SttError>> {
        let pause = pause.map_or(PAUSE, |pause| pause.saturating_sub(AHEAD).max(MIN_PAUSE));
        // These models take one language. Someone who speaks several is
        // better heard with none named.
        let language = match languages.all() {
            [only] => Some(iso_639_1(*only)),
            _ => None,
        };
        let hearing = Hearing {
            voice: self.voice.clone(),
            model: self.model.clone(),
            language,
        };

        Box::pin(async move {
            let (audio, chunks) = mpsc::channel(AUDIO_QUEUE);
            let (said, heard) = mpsc::channel(HEARD_QUEUE);
            // Owned by the session: it ends when the text is done, the
            // provider fails, or the caller drops `heard`.
            tokio::spawn(pump(hearing, Phrases::new(pause), chunks, said));
            Ok(Session { audio, heard })
        })
    }
}

/// What transcribes each phrase.
struct Hearing {
    voice: Arc<Voice>,
    model: String,
    language: Option<&'static str>,
}

impl Hearing {
    async fn hear(&self, pcm: Vec<u8>) -> Result<String, VoiceError> {
        let wav = wav(&pcm);

        if let Some(language) = self.language {
            match self
                .voice
                .hear(&self.model, wav.clone(), Some(language))
                .await
            {
                // A model refuses a language it does not know.
                Err(VoiceError::Provider) => {
                    log::warn!("a phrase is transcribed again without the user's language");
                }
                heard => return heard,
            }
        }

        self.voice.hear(&self.model, wav, None).await
    }
}

/// Cuts the audio into phrases and sends back their words, in order. Audio
/// keeps coming in while a phrase is transcribed.
async fn pump(
    hearing: Hearing,
    mut phrases: Phrases,
    mut chunks: Receiver<Vec<u8>>,
    said: Sender<Result<Heard, SttError>>,
) {
    let mut waiting = VecDeque::new();
    let mut running: Option<BoxFuture<'_, Result<String, VoiceError>>> = None;
    let mut all = String::new();
    let mut open = true;

    loop {
        if running.is_none() {
            if let Some(phrase) = waiting.pop_front() {
                running = Some(Box::pin(hearing.hear(phrase)));
            } else if !open {
                // Nobody may be left to read it; then it is not needed.
                let _ = said.send(Ok(Heard::Done(all))).await;
                return;
            }
        }

        let transcribed = async {
            match running.as_mut() {
                Some(running) => running.await,
                None => pending().await,
            }
        };

        tokio::select! {
            chunk = chunks.recv(), if open => match chunk {
                Some(chunk) => waiting.extend(phrases.push(&chunk)),
                None => {
                    open = false;
                    waiting.extend(phrases.cut());
                }
            },
            heard = transcribed => {
                running = None;
                let text = match heard {
                    Ok(text) => text,
                    Err(VoiceError::Silent) => continue,
                    Err(error) => {
                        log::warn!("transcribing a phrase failed: {error}");
                        // Gone already when the caller stopped waiting too.
                        let _ = said.send(Err(SttError::Provider)).await;
                        return;
                    }
                };
                let words = if all.is_empty() { text } else { format!(" {text}") };
                all.push_str(&words);

                if said.send(Ok(Heard::Delta(words))).await.is_err() {
                    return;
                }
            },
            () = said.closed() => return,
        }
    }
}

/// Sound gathered into the phrase being said.
struct Phrases {
    pcm: Vec<u8>,
    /// Bytes of sound in `pcm`, and of quiet at its end.
    sound: usize,
    quiet: usize,
    /// Bytes of quiet that end a phrase.
    pause: usize,
}

impl Phrases {
    fn new(pause: Duration) -> Self {
        let frames = usize::try_from(pause.as_millis() / 20).unwrap_or(usize::MAX);
        Self {
            pcm: Vec::new(),
            sound: 0,
            quiet: 0,
            pause: frames.saturating_mul(FRAME_BYTES),
        }
    }

    /// Adds `chunk`, and returns the phrases that ended in it.
    fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        let mut ended = Vec::new();

        for frame in chunk.chunks(FRAME_BYTES) {
            self.pcm.extend_from_slice(frame);

            if is_loud(frame.as_chunks::<2>().0) {
                self.sound += frame.len();
                self.quiet = 0;
            } else {
                self.quiet += frame.len();
            }

            if self.sound == 0 {
                let extra = self.pcm.len().saturating_sub(LEAD_IN);
                self.pcm.drain(..extra);
                continue;
            }

            let enough = if self.pcm.len() >= LONG_PHRASE {
                BREATH.min(self.pause)
            } else {
                self.pause
            };

            if self.quiet >= enough || self.pcm.len() >= MAX_PHRASE {
                ended.extend(self.cut());
            }
        }

        ended
    }

    /// Ends the phrase being said; `None` when it holds too little sound.
    fn cut(&mut self) -> Option<Vec<u8>> {
        let pcm = std::mem::take(&mut self.pcm);
        let sound = std::mem::take(&mut self.sound);
        self.quiet = 0;
        (sound >= MIN_SOUND).then_some(pcm)
    }
}

/// `pcm`, 16-bit mono at `TRANSCRIBE_RATE`, as a WAV file.
fn wav(pcm: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 36;
    // A phrase is at most `MAX_PHRASE` and a frame, far below 4 GB.
    let len = u32::try_from(pcm.len()).unwrap_or(u32::MAX - HEADER);
    let mut wav = Vec::with_capacity(pcm.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(HEADER + len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    // PCM, one channel.
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&TRANSCRIBE_RATE.to_le_bytes());
    wav.extend_from_slice(&(TRANSCRIBE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&len.to_le_bytes());
    wav.extend_from_slice(pcm);
    wav
}

/// The two-letter code of `lang`, which these models take, for each of
/// `SPEAKING_CHOICES`; the three-letter one for any other.
fn iso_639_1(lang: Lang) -> &'static str {
    match lang {
        Lang::Eng => "en",
        Lang::Spa => "es",
        Lang::Cat => "ca",
        Lang::Nld => "nl",
        Lang::Fra => "fr",
        Lang::Deu => "de",
        Lang::Ita => "it",
        Lang::Por => "pt",
        Lang::Pol => "pl",
        Lang::Swe => "sv",
        Lang::Dan => "da",
        Lang::Fin => "fi",
        Lang::Ces => "cs",
        Lang::Ron => "ro",
        Lang::Hun => "hu",
        Lang::Ell => "el",
        Lang::Tur => "tr",
        Lang::Rus => "ru",
        Lang::Ukr => "uk",
        Lang::Ara => "ar",
        Lang::Heb => "he",
        Lang::Hin => "hi",
        Lang::Jpn => "ja",
        Lang::Kor => "ko",
        Lang::Cmn => "zh",
        other => other.code(),
    }
}

#[cfg(test)]
#[path = "../../tests/voice_stt_recorded.rs"]
mod tests;
