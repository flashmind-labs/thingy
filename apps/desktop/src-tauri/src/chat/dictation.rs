//! Dictation in the chat prompt: the microphone streams to the server's
//! live transcription, and its words come back to the window as they are
//! heard. The server holds the transcription key. A phone set to write
//! dictation itself sends the server nothing.

use super::phone_speech::{Failure, Heard, Recognizer};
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
use tauri::{AppHandle, State, async_runtime::JoinHandle, ipc::Channel};
use thingy_desktop_core::state::SpeechLanguage;
use thingy_proto::{
    ApiError, Dictation, Transcription,
    client::{Replies, Uplink},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep, sleep_until, timeout},
};

/// Whether the page records and sends its sound with `dictation_audio`, as on
/// phones. On a Mac the microphone opens here.
const PAGE_RECORDS: bool = cfg!(any(target_os = "android", target_os = "ios"));
/// Microphone chunks waiting to go up, a few seconds' worth.
const MIC_CHUNKS: usize = 64;
/// How long stopping waits for the last words.
const FINISH_WAIT: Duration = Duration::from_secs(8);
/// How long Talk keeps one transcription before it opens the next, at the
/// first moment nobody is mid-sentence. The server ends one after five
/// minutes of sound, wherever the user is in what they say.
const TALK_RENEW: Duration = Duration::from_secs(4 * 60);
/// How long nobody speaks for Talk to open the next transcription, longer
/// than the server takes to settle words.
const TALK_LULL: Duration = Duration::from_secs(2);
/// The microphone level, from 0 to 1, that counts as somebody speaking.
const TALK_LOUD: f32 = 0.08;
/// How long Talk waits for the last words of the transcription it leaves.
const TALK_LAST: Duration = Duration::from_secs(3);
/// How long a transcription lasts for Talk to count it as one that worked.
const TALK_WORKED: Duration = Duration::from_secs(30);
/// Transcriptions in a row that ended early with no words, before Talk gives up.
const TALK_TRIES: u32 = 5;
/// How long Talk waits before it opens another after one failed.
const TALK_RETRY: Duration = Duration::from_secs(1);

pub(crate) const NOT_SET_UP: &str = "Voice is not set up on your assistant yet.";
const MIC_DENIED: &str =
    "Thingy cannot hear you. Allow it in System Settings, Privacy & Security, Microphone.";
const NO_DICTATION: &str = "Dictation is not available on this computer yet.";
const NO_MIC: &str = "The microphone did not start. Try again in a moment.";
const NOT_LISTENING: &str = "No dictation is listening.";
const BUSY: &str = "Voice is busy in another window or on another device. Try again in a moment.";
const NO_LANGUAGE: &str =
    "This phone does not have your dictation language. Pick it again in Settings, Voice.";
const PHONE_FAILED: &str = "The phone's speech recognition did not start. Try again in a moment.";
const PHONE_MIC_DENIED: &str =
    "Allow the microphone for Thingy in your phone's settings, then try again.";
const TALK_BROKE: &str = "Talk stopped: the connection to your assistant was lost.";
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
    /// The label of the window it writes to.
    window: String,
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

    /// Stops the one `window` runs, as that window closes: a closed window
    /// must not go on listening. Its last words still come.
    pub fn stop_in(&self, window: &str) {
        let speech = self
            .running()
            .as_mut()
            .filter(|r| r.window == window)
            .and_then(|r| r.speech.take());
        end(speech);
    }
}

/// Starts dictating into `on_event`, ending one that runs. With `talk` it
/// listens until told to stop, through as many transcriptions as that takes.
#[tauri::command]
pub fn dictation_start(
    app: AppHandle,
    window: tauri::WebviewWindow,
    thingy: Service<'_>,
    dictations: State<'_, Arc<Dictations>>,
    on_event: Channel<DictationEvent>,
    talk: Option<bool>,
) {
    let talk = talk.unwrap_or_default();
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
        dictate(&app, &thingy, source, talk, &emit).await;
    });
    *running = Some(Running {
        window: window.label().to_owned(),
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
    end(dictations.running().as_mut().and_then(|r| r.speech.take()));
}

fn end(speech: Option<Speech>) {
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
async fn dictate(
    app: &AppHandle,
    thingy: &Arc<Thingy>,
    source: Source,
    talk: bool,
    emit: &impl Fn(DictationEvent),
) {
    let ended = match (source, thingy.dictation_language()) {
        (Source::Page(sound), Some(language)) => listen_on_phone(app, &language, sound, emit).await,
        (source, _) => listen(thingy, source, talk, emit).await,
    };

    if let Err(message) = ended {
        emit(DictationEvent::Failed { message });
    }
}

/// A dictation the phone writes itself.
async fn listen_on_phone(
    app: &AppHandle,
    language: &SpeechLanguage,
    mut sound: mpsc::Receiver<MicChunk>,
    emit: &impl Fn(DictationEvent),
) -> Result<(), String> {
    let (recognizer, mut heard) = Recognizer::start(app, language).await.map_err(|e| {
        log::warn!("dictation on the phone did not start: {e}");
        PHONE_FAILED.to_owned()
    })?;
    // Words that never settled, and whether any did.
    let mut unsettled = String::new();
    let mut settled = false;
    // Set once the speech ended: when to stop waiting for the last words.
    let mut ends: Option<Instant> = None;

    loop {
        let event = tokio::select! {
            chunk = sound.recv(), if ends.is_none() => {
                let sent = match chunk {
                    Some(chunk) => {
                        emit(DictationEvent::Level { level: chunk.level });
                        recognizer.hear(chunk).await
                    }
                    None => {
                        ends = Some(Instant::now() + FINISH_WAIT);
                        recognizer.finish().await
                    }
                };

                if let Err(e) = sent {
                    // The recognizer says why it stopped in an event of its own.
                    log::warn!("dictation on the phone took no more sound: {e}");
                    ends.get_or_insert_with(|| Instant::now() + FINISH_WAIT);
                }
                continue;
            }
            event = heard.recv() => event.unwrap_or(Heard::Done),
            () = sleep_until(ends.unwrap_or_else(Instant::now)), if ends.is_some() => {
                log::warn!("dictation's last words did not come from the phone in time");
                Heard::Done
            }
        };

        match event {
            Heard::Ready => emit(DictationEvent::Listening),
            Heard::Partial { text } => {
                unsettled = after(settled, text);
                emit(DictationEvent::Partial {
                    text: unsettled.clone(),
                });
            }
            Heard::Words { text } => {
                emit(DictationEvent::Words {
                    text: after(settled, text),
                });
                unsettled.clear();
                settled = true;
            }
            Heard::Done
            | Heard::Failed {
                reason: Failure::Silence,
                ..
            } => {
                if !unsettled.is_empty() {
                    emit(DictationEvent::Words { text: unsettled });
                }
                emit(DictationEvent::Done);
                return Ok(());
            }
            Heard::Failed { reason, code } => {
                log::warn!("dictation on the phone failed: {reason:?}, error {code}");
                return Err(match reason {
                    Failure::Language => NO_LANGUAGE,
                    Failure::Microphone => PHONE_MIC_DENIED,
                    Failure::Busy => BUSY,
                    Failure::Silence | Failure::Other => BROKE,
                }
                .to_owned());
            }
        }
    }
}

/// `text` as it follows words already settled, which the phone hands over
/// without the space between.
fn after(settled: bool, text: String) -> String {
    if settled && !text.is_empty() && !text.starts_with(char::is_whitespace) {
        format!(" {text}")
    } else {
        text
    }
}

/// Why a transcription ended before the speech did.
enum Cut {
    /// Talk opens another in a quiet moment, before the server ends it.
    Renew,
    /// The server heard as much as it takes at once.
    Full,
    /// It broke off.
    Broke,
}

async fn listen(
    thingy: &Arc<Thingy>,
    source: Source,
    talk: bool,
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
    let mut opened = Instant::now();
    // When somebody last spoke, as far as the microphone tells.
    let mut spoke = opened;
    // Whether words that may still change are waiting to settle.
    let mut unsettled = false;
    let mut failures = 0;
    emit(DictationEvent::Listening);

    while audio.is_some() {
        let cut = tokio::select! {
            chunk = sound.recv() => {
                let Some(chunk) = chunk else {
                    // The page's sound ended, or the engine stopped by itself;
                    // the words so far still come.
                    audio = None;
                    let _ = uplink.finish();
                    continue;
                };
                emit(DictationEvent::Level { level: chunk.level });

                if chunk.level >= TALK_LOUD {
                    spoke = Instant::now();
                }

                match uplink.send(&ByteBuf::from(chunk.pcm)).await {
                    Ok(())
                        if talk
                            && !unsettled
                            && opened.elapsed() >= TALK_RENEW
                            && spoke.elapsed() >= TALK_LULL =>
                    {
                        Cut::Renew
                    }
                    Ok(()) => continue,
                    Err(e) => {
                        log::warn!("dictation audio stopped going up: {e:#}");
                        Cut::Broke
                    }
                }
            }
            () = told_to_stop(&mut stopped) => {
                // Finishing the uplink tells the server the speech ended.
                audio = None;
                let _ = uplink.finish();
                continue;
            }
            heard = words.next() => match heard {
                Ok(Some(Dictation::Words { text })) => {
                    unsettled = false;
                    failures = 0;
                    emit(DictationEvent::Words { text });
                    continue;
                }
                Ok(Some(Dictation::Partial { text })) => {
                    unsettled = !text.is_empty();
                    emit(DictationEvent::Partial { text });
                    continue;
                }
                Ok(Some(Dictation::Done { .. })) => Cut::Full,
                Ok(Some(Dictation::Unavailable {})) => return Err(NOT_SET_UP.to_owned()),
                Ok(None) => {
                    log::warn!("dictation ended without its last words");
                    Cut::Broke
                }
                Err(e) => {
                    log::warn!("dictation failed: {e:#}");
                    Cut::Broke
                }
            },
        };

        if !talk {
            return match cut {
                Cut::Renew | Cut::Full => {
                    emit(DictationEvent::Done);
                    Ok(())
                }
                Cut::Broke => Err(BROKE.to_owned()),
            };
        }

        // The last transcription gives its place back before the next opens;
        // the microphone's sound waits meanwhile.
        let _ = uplink.finish();

        if matches!(cut, Cut::Renew) {
            // Its last words count, and its place is free only once it ends.
            let last = async {
                while let Ok(Some(heard)) = words.next().await {
                    match heard {
                        Dictation::Words { text } => emit(DictationEvent::Words { text }),
                        Dictation::Partial { text } => emit(DictationEvent::Partial { text }),
                        Dictation::Done { .. } | Dictation::Unavailable {} => break,
                    }
                }
            };

            if timeout(TALK_LAST, last).await.is_err() {
                log::warn!("talk's last words before a new transcription did not come in time");
            }
        }

        if unsettled {
            unsettled = false;
            emit(DictationEvent::Partial {
                text: String::new(),
            });
        }

        // One that ran for a while worked, even if nobody spoke.
        if opened.elapsed() >= TALK_WORKED {
            failures = 0;
        } else {
            failures += 1;
        }

        drop(words);
        (uplink, words) = tokio::select! {
            again = open_again(thingy, &mut failures) => again?,
            () = told_to_stop(&mut stopped) => {
                emit(DictationEvent::Done);
                return Ok(());
            }
        };
        opened = Instant::now();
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

/// Opens the transcription Talk goes on with, trying again a few times.
/// `failures` counts those in a row that heard no words.
async fn open_again(
    thingy: &Thingy,
    failures: &mut u32,
) -> Result<(Uplink<ByteBuf>, Words), String> {
    loop {
        if *failures > 0 {
            if *failures >= TALK_TRIES {
                return Err(TALK_BROKE.to_owned());
            }

            sleep(TALK_RETRY * *failures).await;
        }

        match open(thingy).await {
            Ok(opened) => return Ok(opened),
            Err(e) => {
                log::warn!("talk did not open its next transcription: {e}");
                *failures += 1;
            }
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
