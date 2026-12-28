//! Dictation in the chat prompt: the microphone streams to the server's
//! live transcription, and its words come back to the window as they are
//! heard. The server holds the transcription key.

use crate::{
    error::{DesktopError, Result, unknown_op},
    thingy::{Service, Thingy},
    voice::audio::{Audio, MicChunk, MicDenied, level},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_bytes::ByteBuf;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tauri::{State, async_runtime::JoinHandle, ipc::Channel};
use thingy_proto::{
    ApiError, Dictation, Transcription,
    client::{Replies, Uplink},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

/// Whether the page records and sends its sound with `dictation_audio`, as on
/// phones. On a Mac the microphone opens here.
const PAGE_RECORDS: bool = cfg!(any(target_os = "android", target_os = "ios"));
/// Microphone chunks waiting to go up, a few seconds' worth.
const MIC_CHUNKS: usize = 64;
/// How long stopping waits for the last words.
const FINISH_WAIT: Duration = Duration::from_secs(8);

pub(crate) const NOT_SET_UP: &str = "Voice is not set up on your assistant yet.";
const MIC_DENIED: &str =
    "Thingy cannot hear you. Allow it in System Settings, Privacy & Security, Microphone.";
const NO_DICTATION: &str = "Dictation is not available on this computer yet.";
const NO_MIC: &str = "The microphone did not start. Try again in a moment.";
const NOT_LISTENING: &str = "No dictation is listening.";
const BUSY: &str = "Voice is busy in another window or on another device. Try again in a moment.";
const BROKE: &str = "Dictation stopped. Your words so far are kept.";

/// What a dictation tells the chat window.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DictationEvent {
    /// The microphone is open and the words will come.
    Listening,
    /// How loud the microphone is, from 0 to 1.
    Level {
        level: f32,
    },
    /// Settled words to add to the prompt; the words that may still change
    /// go.
    Words {
        text: String,
    },
    /// The words after the settled ones that may still change, replacing
    /// the last ones.
    Partial {
        text: String,
    },
    /// It ended, and every word is in.
    Done,
    Failed {
        message: String,
    },
}

/// The dictation running, at most one.
#[derive(Default)]
pub struct Dictations {
    running: Mutex<Option<Running>>,
}

struct Running {
    /// `None` once the speech ended.
    speech: Option<Speech>,
    task: JoinHandle<()>,
}

/// How a dictation that listens hears that the speech ended.
enum Speech {
    /// The microphone here closes when told.
    Here(oneshot::Sender<()>),
    /// The page's sound ends when this closes, after the chunks in it.
    Page(mpsc::Sender<MicChunk>),
}

/// Where a dictation's sound comes from.
enum Source {
    Here(oneshot::Receiver<()>),
    Page(mpsc::Receiver<MicChunk>),
}

impl Dictations {
    fn running(&self) -> std::sync::MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Starts dictating into `on_event`, ending one that runs.
#[tauri::command]
pub fn dictation_start(
    thingy: Service<'_>,
    dictations: State<'_, Arc<Dictations>>,
    on_event: Channel<DictationEvent>,
) {
    let thingy = thingy.inner().clone();
    let (speech, source) = if PAGE_RECORDS {
        let (chunks, sound) = mpsc::channel(MIC_CHUNKS);
        (Speech::Page(chunks), Source::Page(sound))
    } else {
        let (stop, stopped) = oneshot::channel();
        (Speech::Here(stop), Source::Here(stopped))
    };
    let mut running = dictations.running();

    if let Some(old) = running.take() {
        old.task.abort();
    }

    let task = tauri::async_runtime::spawn(async move {
        let emit = |event: DictationEvent| {
            // A window that closed hears nothing more.
            let _ = on_event.send(event);
        };
        dictate(&thingy, source, &emit).await;
    });
    *running = Some(Running {
        speech: Some(speech),
        task,
    });
}

/// Takes the next sound of the page's microphone: base64 of 16-bit
/// little-endian mono PCM at the rate the server takes.
#[tauri::command]
pub async fn dictation_audio(
    dictations: State<'_, Arc<Dictations>>,
    pcm: String,
) -> std::result::Result<(), String> {
    let pcm = STANDARD
        .decode(pcm)
        .map_err(|e| format!("the sound is not base64: {e}"))?;
    let chunks = match dictations
        .running()
        .as_ref()
        .and_then(|r| r.speech.as_ref())
    {
        Some(Speech::Page(chunks)) => chunks.clone(),
        Some(Speech::Here(_)) | None => return Err(NOT_LISTENING.to_owned()),
    };

    let samples: Vec<f32> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| f32::from(i16::from_le_bytes(*s)) / f32::from(i16::MAX))
        .collect();
    let level = level(&samples);
    chunks
        .send(MicChunk { pcm, level })
        .await
        .map_err(|_| NOT_LISTENING.to_owned())
}

/// Stops listening; the last words still come, then `Done`.
#[tauri::command]
pub fn dictation_stop(dictations: State<'_, Arc<Dictations>>) {
    let speech = dictations.running().as_mut().and_then(|r| r.speech.take());

    match speech {
        Some(Speech::Here(stop)) => {
            // A dictation that ended needs no stopping.
            let _ = stop.send(());
        }
        Some(Speech::Page(chunks)) => drop(chunks),
        None => {}
    }
}

/// Ends the dictation now, without its last words.
#[tauri::command]
pub fn dictation_cancel(dictations: State<'_, Arc<Dictations>>) {
    if let Some(running) = dictations.running().take() {
        running.task.abort();
    }
}

/// One dictation, from opening the microphone to its last words.
async fn dictate(thingy: &Arc<Thingy>, source: Source, emit: &impl Fn(DictationEvent)) {
    if let Err(message) = listen(thingy, source, emit).await {
        emit(DictationEvent::Failed { message });
    }
}

async fn listen(
    thingy: &Arc<Thingy>,
    source: Source,
    emit: &impl Fn(DictationEvent),
) -> Result<(), String> {
    let (mut uplink, mut words) = open(thingy).await.map_err(|e| {
        log::warn!("dictation did not open: {e}");
        opening_failed(&e).to_owned()
    })?;
    let (mut sound, mut stopped, audio) = match source {
        Source::Page(sound) => (sound, None, None),
        Source::Here(stopped) => {
            let (sound, audio) = open_microphone(thingy, &mut words).await?;
            (sound, Some(stopped), Some(audio))
        }
    };
    // `None` once the speech ended, which frees a microphone opened here.
    let mut audio = Some(audio);
    emit(DictationEvent::Listening);

    loop {
        tokio::select! {
            chunk = sound.recv(), if audio.is_some() => {
                let Some(chunk) = chunk else {
                    // The page's sound ended, or the engine stopped by itself;
                    // the words so far still come.
                    audio = None;
                    let _ = uplink.finish();
                    continue;
                };
                emit(DictationEvent::Level { level: chunk.level });

                if let Err(e) = uplink.send(&ByteBuf::from(chunk.pcm)).await {
                    log::warn!("dictation audio stopped going up: {e:#}");
                    return Err(BROKE.to_owned());
                }
            }
            () = told_to_stop(&mut stopped), if audio.is_some() => {
                // Finishing the uplink tells the server the speech ended.
                audio = None;
                let _ = uplink.finish();
            }
            heard = words.next() => match heard {
                Ok(Some(Dictation::Words { text })) => emit(DictationEvent::Words { text }),
                Ok(Some(Dictation::Partial { text })) => emit(DictationEvent::Partial { text }),
                Ok(Some(Dictation::Done { .. })) => {
                    emit(DictationEvent::Done);
                    return Ok(());
                }
                Ok(Some(Dictation::Unavailable {})) => return Err(NOT_SET_UP.to_owned()),
                Ok(None) => {
                    log::warn!("dictation ended without its last words");
                    return Err(BROKE.to_owned());
                }
                Err(e) => {
                    log::warn!("dictation failed: {e:#}");
                    return Err(BROKE.to_owned());
                }
            },
        }

        if audio.is_none() {
            break;
        }
    }

    // The last words, once the audio ended.
    let last = timeout(FINISH_WAIT, async {
        loop {
            match words.next().await {
                Ok(Some(Dictation::Words { text })) => emit(DictationEvent::Words { text }),
                Ok(Some(Dictation::Partial { text })) => emit(DictationEvent::Partial { text }),
                Ok(Some(Dictation::Unavailable {})) => return Err(NOT_SET_UP.to_owned()),
                Ok(Some(Dictation::Done { .. })) => return Ok(()),
                Ok(None) => return Ok(()),
                Err(e) => {
                    log::warn!("dictation failed at its end: {e:#}");
                    return Ok(());
                }
            }
        }
    })
    .await;

    match last {
        Ok(Err(message)) => Err(message),
        Ok(Ok(())) => {
            emit(DictationEvent::Done);
            Ok(())
        }
        Err(_) => {
            log::warn!("dictation's last words did not come in time");
            emit(DictationEvent::Done);
            Ok(())
        }
    }
}

/// Waits for the stop of a microphone opened here; the page's sound ends by
/// itself instead.
async fn told_to_stop(stopped: &mut Option<oneshot::Receiver<()>>) {
    match stopped {
        Some(stopped) => {
            // A dictation let go of stops too.
            let _ = stopped.await;
        }
        None => std::future::pending().await,
    }
}

/// Opens this computer's microphone: its sound, and the engine that records
/// until it is dropped.
async fn open_microphone(
    thingy: &Arc<Thingy>,
    words: &mut Words,
) -> Result<(mpsc::Receiver<MicChunk>, Audio), String> {
    if cfg!(not(target_os = "macos")) {
        return Err(NO_DICTATION.to_owned());
    }

    let (mic, sound) = mpsc::channel::<MicChunk>(MIC_CHUNKS);
    let mics = thingy.mics();
    // Opening asks macOS for the microphone the first time, and waits. A
    // server with no voice says so meanwhile, and the engine closes as it
    // opens.
    let opening = tauri::async_runtime::spawn_blocking(move || Audio::open(Some(mic), mics));
    let opened = tokio::select! {
        opened = opening => opened,
        heard = words.next() => return Err(match heard {
            Ok(Some(Dictation::Unavailable {})) => NOT_SET_UP.to_owned(),
            other => {
                log::warn!("dictation ended before the microphone opened: {other:?}");
                BROKE.to_owned()
            }
        }),
    };
    let audio = opened
        .map_err(|e| {
            log::warn!("the microphone did not start: {e}");
            NO_MIC.to_owned()
        })?
        .map_err(|e| {
            log::warn!("the microphone did not start: {e:#}");
            if e.is::<MicDenied>() {
                MIC_DENIED
            } else {
                NO_MIC
            }
            .to_owned()
        })?;

    Ok((sound, audio))
}

/// Where the words come from: `Dictate`, or `Transcribe` on a server from
/// before it, which sends only settled words.
enum Words {
    Dictate(Replies<Dictation>),
    Transcribe(Replies<Transcription>),
}

impl Words {
    async fn next(&mut self) -> anyhow::Result<Option<Dictation>> {
        match self {
            Self::Dictate(replies) => replies.next().await,
            Self::Transcribe(replies) => Ok(replies.next().await?.map(dictation)),
        }
    }
}

/// What `Transcribe` heard, as `Dictate` says it.
pub(crate) fn dictation(heard: Transcription) -> Dictation {
    match heard {
        Transcription::Delta { text } => Dictation::Words { text },
        Transcription::Done { text } => Dictation::Done { text },
        Transcription::Unavailable {} => Dictation::Unavailable {},
    }
}

async fn open(thingy: &Thingy) -> Result<(Uplink<ByteBuf>, Words)> {
    match thingy.dictate().await {
        Ok((uplink, replies)) => Ok((uplink, Words::Dictate(replies))),
        Err(e) if unknown_op(&e) => {
            let (uplink, replies) = thingy.transcribe().await?;
            Ok((uplink, Words::Transcribe(replies)))
        }
        Err(e) => Err(e),
    }
}

/// What the window says when the dictation did not open.
pub(crate) fn opening_failed(e: &DesktopError) -> &'static str {
    match e {
        DesktopError::Api(ApiError::Conflict { .. }) => BUSY,
        _ => "Could not reach your assistant. Try again in a moment.",
    }
}
