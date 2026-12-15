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
    voice::stt::{Heard, Session, SttError},
};
use serde_bytes::ByteBuf;
use std::time::Duration;
use tokio::time::timeout;

/// How long the provider gets to finish once the audio ended.
const FINISH_WAIT: Duration = Duration::from_secs(10);
/// How long the client may send nothing before the transcription ends.
const IDLE: Duration = Duration::from_secs(30);
/// The longest a live transcription runs.
const MAX_LENGTH: Duration = Duration::from_secs(6 * 60);
/// The RMS level of a chunk that holds sound, such as speech, rather than
/// a quiet room: about -30 dBFS.
const LOUD_RMS: f64 = 1000.0;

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

    match cx.app.transcribe_live(cx.user.id(), pause).await {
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
    match timeout(MAX_LENGTH, relay(live.session, uplink, words, IDLE)).await {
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
pub(super) async fn relay(
    session: Session,
    chunks: &mut impl Chunks,
    words: &impl Words,
    idle: Duration,
) -> Reply<()> {
    let Session { audio, mut heard } = session;
    let mut audio = Some(audio);
    let mut total = 0usize;
    // The loudest sample, and how much audio held sound, to tell silence
    // or a lone click from speech nobody understood.
    let mut peak = 0u16;
    let mut loud = 0usize;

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

                            if rms(samples) >= LOUD_RMS {
                                loud += chunk.len();
                            }
                            if total > MAX_TRANSCRIBE_BYTES {
                                return Err(ApiError::bad_request("too much audio"));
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
            },
            None => match timeout(FINISH_WAIT, heard.recv()).await {
                Ok(event) => event,
                Err(_) => {
                    log::warn!("live transcription did not finish");
                    return Err(ApiError::Internal {});
                }
            },
        };

        match event {
            Some(Ok(Heard::Done(text))) => {
                log::info!(
                    "live transcription done: {total} bytes of audio, {loud} of them loud, peak {peak}, {} chars heard",
                    text.chars().count()
                );
                words.say(Heard::Done(text)).await?;
                return Ok(());
            }
            Some(Ok(heard)) => words.say(heard).await?,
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
