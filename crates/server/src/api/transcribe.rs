//! `Transcribe` and `Dictate`: the app streams speech up and the words come
//! back as recognized.

use super::Reply;
use crate::{
    api::router::{Closed, Cx, Sink, Uplink},
    app::LiveTranscription,
    protocol::{
        ApiError, Dictate, Dictation, MAX_TRANSCRIBE_BYTES, TRANSCRIBE_RATE, Transcribe,
        Transcription,
    },
    voice::stt::{Heard, Languages, Session, SttError},
};
use serde_bytes::ByteBuf;
use std::time::Duration;
use tokio::time::{Instant, sleep_until, timeout};

/// How long the provider gets to finish once the audio ended.
const FINISH_WAIT: Duration = Duration::from_secs(10);
/// How long the client may send nothing before the transcription ends.
const IDLE: Duration = Duration::from_secs(30);
/// How long a live transcription takes audio. Then it ends with its words,
/// as at `MAX_TRANSCRIBE_BYTES`, and live mode opens the next one at once.
const MAX_LENGTH: Duration = Duration::from_secs(6 * 60);
/// The RMS level of a frame that holds sound, such as speech, rather than
/// a quiet room: about -40 dBFS. A Bluetooth headset can keep speech under
/// -30 dBFS, and a quiet room sits near -60 dBFS.
const LOUD_RMS: f64 = 300.0;
/// The samples whose level is judged together, 20 ms. A chunk from the app
/// holds about 170 ms, and a short word with quiet around it in the same
/// chunk averaged below `LOUD_RMS`, so its words were dropped.
const FRAME_SAMPLES: usize = TRANSCRIBE_RATE as usize / 50;
/// How much loud audio a transcription needs before its words count, a
/// fifth of a second: less is a quiet room, where a provider can hear words
/// that nobody said.
const MIN_LOUD_BYTES: usize = TRANSCRIBE_RATE as usize * 2 / 5;

pub(super) async fn transcribe(
    cx: Cx,
    req: Transcribe,
    mut uplink: Uplink<ByteBuf>,
    sink: Sink<Transcription>,
) -> Reply<()> {
    match open(&cx, req.sample_rate, None).await? {
        Some(live) => run(live, &mut uplink, &sink).await,
        None => Ok(sink.send(&Transcription::Unavailable {}).await?),
    }
}

pub(super) async fn dictate(
    cx: Cx,
    req: Dictate,
    mut uplink: Uplink<ByteBuf>,
    sink: Sink<Dictation>,
) -> Reply<()> {
    let pause = req.pause_ms.map(|ms| Duration::from_millis(u64::from(ms)));

    match open(&cx, req.sample_rate, pause).await? {
        Some(live) => run(live, &mut uplink, &sink).await,
        None => Ok(sink.send(&Dictation::Unavailable {}).await?),
    }
}

/// Opens a live transcription for the caller; `None` when the server has none.
async fn open(
    cx: &Cx,
    sample_rate: u32,
    pause: Option<Duration>,
) -> Reply<Option<LiveTranscription>> {
    if sample_rate != TRANSCRIBE_RATE {
        return Err(ApiError::bad_request(format!(
            "audio must be at {TRANSCRIBE_RATE} Hz"
        )));
    }

    let languages = match cx.user.spoken_languages().await {
        Ok(memory) => memory
            .as_deref()
            .map(Languages::named_in)
            .unwrap_or_default(),
        Err(error) => {
            log::warn!("unable to read the user's languages: {error}");
            Languages::default()
        }
    };

    match cx.app.transcribe_live(cx.user.id(), pause, languages).await {
        Ok(live) => Ok(Some(live)),
        Err(SttError::Unavailable) => Ok(None),
        // A conflict, so the app can wait for a slot quietly.
        Err(SttError::Busy) => Err(ApiError::Conflict {
            message: "too many live transcriptions at once".into(),
        }),
        Err(SttError::Provider) => Err(ApiError::Internal {}),
    }
}

async fn run(
    live: LiveTranscription,
    uplink: &mut Uplink<ByteBuf>,
    words: &impl Words,
) -> Reply<()> {
    let relayed = relay(live.session, &live.languages, uplink, words, IDLE);

    // The provider gets its time to finish after the audio ends.
    match timeout(MAX_LENGTH + FINISH_WAIT, relayed).await {
        Ok(relayed) => relayed,
        Err(_) => Err(ApiError::bad_request("the transcription ran too long")),
    }
}

/// Where the audio comes from: the client's uplink, or a list in tests.
pub(super) trait Chunks {
    async fn next_chunk(&mut self) -> Result<Option<ByteBuf>, ApiError>;
}

impl Chunks for Uplink<ByteBuf> {
    async fn next_chunk(&mut self) -> Result<Option<ByteBuf>, ApiError> {
        self.next().await
    }
}

/// Where the words go.
pub(super) trait Words {
    async fn say(&self, heard: Heard) -> Result<(), Closed>;
}

/// `Transcribe` has no words that may still change, so they are left out.
impl Words for Sink<Transcription> {
    async fn say(&self, heard: Heard) -> Result<(), Closed> {
        match heard {
            Heard::Delta(text) => self.send(&Transcription::Delta { text }).await,
            Heard::Partial(_) => Ok(()),
            Heard::Done(text) => self.send(&Transcription::Done { text }).await,
        }
    }
}

impl Words for Sink<Dictation> {
    async fn say(&self, heard: Heard) -> Result<(), Closed> {
        self.send(&match heard {
            Heard::Delta(text) => Dictation::Words { text },
            Heard::Partial(text) => Dictation::Partial { text },
            Heard::Done(text) => Dictation::Done { text },
        })
        .await
    }
}

/// Feeds the client's audio to `session` and its words back; a client quiet for `idle` is cut off.
/// Past `MAX_LENGTH` or `MAX_TRANSCRIBE_BYTES` the audio ends and the words heard come back, so
/// live mode, which listens all along, opens another. Words heard before there was enough loud
/// audio, or in a script none of `languages` is written in, are dropped: a
/// provider guessing at a quiet room makes them up.
pub(super) async fn relay(
    session: Session,
    languages: &Languages,
    chunks: &mut impl Chunks,
    words: &impl Words,
    idle: Duration,
) -> Reply<()> {
    let Session { audio, mut heard } = session;
    let mut audio = Some(audio);
    let started = Instant::now();
    let ends = started + MAX_LENGTH;
    let mut total = 0usize;
    // The loudest sample, and how much audio held sound, to tell silence
    // or a lone click from speech nobody understood.
    let mut peak = 0u16;
    let mut loud = 0usize;
    // The settled words passed on, and how many characters were dropped.
    let mut kept = String::new();
    let mut dropped = 0usize;
    // Whether any words went on yet, to log how long the first took.
    let mut passed_any = false;

    loop {
        let event = match audio.as_ref() {
            Some(to) => tokio::select! {
                chunk = timeout(idle, chunks.next_chunk()) => {
                    let Ok(chunk) = chunk else {
                        return Err(ApiError::bad_request("no audio came for too long"));
                    };

                    match chunk? {
                        Some(chunk) => {
                            total += chunk.len();
                            let samples = chunk.as_chunks::<2>().0;
                            peak = samples
                                .iter()
                                .map(|s| i16::from_le_bytes(*s).unsigned_abs())
                                .fold(peak, u16::max);

                            loud += loud_bytes(samples);
                            if total > MAX_TRANSCRIBE_BYTES {
                                // Dropping the sender ends it with what it heard.
                                audio = None;
                                continue;
                            }

                            if to.send(chunk.into_vec()).await.is_err() {
                                // The provider stopped; its reason comes through `heard`.
                                audio = None;
                            }
                        }
                        // Dropping the sender tells the provider the speech ended.
                        None => audio = None,
                    }
                    continue;
                }
                event = heard.recv() => event,
                () = sleep_until(ends) => {
                    audio = None;
                    continue;
                }
            },
            None => match timeout(FINISH_WAIT, heard.recv()).await {
                Ok(event) => event,
                Err(_) => {
                    log::warn!("live transcription did not finish");
                    return Err(ApiError::Internal {});
                }
            },
        };

        let believable =
            |text: &str| text.is_empty() || (loud >= MIN_LOUD_BYTES && languages.could_write(text));

        match event {
            Some(Ok(Heard::Done(text))) => {
                log::info!(
                    "live transcription done: {total} bytes of audio, {loud} of them loud, peak {peak}, {} chars heard, {} kept, {dropped} dropped",
                    text.chars().count(),
                    kept.chars().count(),
                );
                // The provider's own text, unless some of it was dropped.
                let text = if dropped == 0 { text } else { kept };
                words.say(Heard::Done(text)).await?;
                return Ok(());
            }
            Some(Ok(Heard::Delta(text))) => {
                if believable(&text) {
                    // Words kept after dropped ones have nothing before them to follow.
                    let text = if kept.is_empty() && dropped > 0 {
                        text.trim_start().to_owned()
                    } else {
                        text
                    };
                    note_first(&mut passed_any, started, &text);
                    kept.push_str(&text);
                    words.say(Heard::Delta(text)).await?;
                } else {
                    log::info!(
                        "live transcription dropped {} chars heard {} ms in: {loud} of {total} bytes loud, peak {peak}",
                        text.chars().count(),
                        started.elapsed().as_millis(),
                    );
                    dropped += text.chars().count();
                    // Clears words that may still change, shown before.
                    words.say(Heard::Partial(String::new())).await?;
                }
            }
            Some(Ok(Heard::Partial(text))) => {
                if believable(&text) {
                    note_first(&mut passed_any, started, &text);
                    words.say(Heard::Partial(text)).await?;
                }
            }
            Some(Err(e)) => {
                log::warn!("live transcription failed: {e}");
                return Err(ApiError::Internal {});
            }
            None => {
                log::warn!("live transcription ended without its text");
                return Err(ApiError::Internal {});
            }
        }
    }
}

/// Logs how long the first words a transcription passed on took.
fn note_first(passed_any: &mut bool, started: Instant, text: &str) {
    if *passed_any || text.is_empty() {
        return;
    }

    *passed_any = true;
    log::info!(
        "live transcription passed on its first words {} ms in",
        started.elapsed().as_millis()
    );
}

/// How many bytes of 16-bit little-endian `samples` are in frames at
/// `LOUD_RMS` or above.
fn loud_bytes(samples: &[[u8; 2]]) -> usize {
    samples
        .chunks(FRAME_SAMPLES)
        .filter(|frame| rms(frame) >= LOUD_RMS)
        .map(|frame| frame.len() * 2)
        .sum()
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

#[cfg(test)]
#[path = "../tests/api_transcribe.rs"]
mod tests;
