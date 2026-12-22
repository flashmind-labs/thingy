//! Live transcription through ElevenLabs Scribe's realtime websocket.
//!
//! The session connects to `/v1/speech-to-text/realtime` with the key in the
//! `xi-api-key` header and its options in the query. ElevenLabs opens with
//! `session_started`; OpenRouter relays the same messages from its own
//! address, with its key as a bearer token. The audio goes up as base64 `input_audio_chunk`
//! messages, and `partial_transcript` (words that may still change) and
//! `committed_transcript` (a settled stretch, cut where the speaker paused)
//! come back. When the audio ends a last chunk commits the rest.

use super::{AUDIO_QUEUE, HEARD_QUEUE, Heard, Languages, RealtimeStt, Session, SttError};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{SinkExt, StreamExt, future::BoxFuture};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thingy_proto::TRANSCRIBE_RATE;
use tokio::{
    net::TcpStream,
    sync::mpsc::{self, Receiver, Sender},
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        http::{HeaderValue, Request},
    },
};
use url::Url;

/// Where ElevenLabs serves its API.
const ELEVENLABS_URL: &str = "wss://api.elevenlabs.io";
const API_KEY_HEADER: &str = "xi-api-key";
/// Where OpenRouter relays ElevenLabs' realtime models, in alpha.
const OPENROUTER_URL: &str = "wss://openrouter.ai";
/// How long ElevenLabs may take to open a session.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long ElevenLabs gets to settle the last words after the audio ends.
const DONE_WAIT: Duration = Duration::from_secs(5);
/// How long to wait for more words after a commit once the audio ended: a
/// commit of words said before the end can arrive just after it.
const SETTLE_QUIET: Duration = Duration::from_millis(300);
/// How long closing the socket may take.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
/// The most audio one `input_audio_chunk` may carry.
const MAX_CHUNK_BYTES: usize = 256 * 1024;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The quiet, in seconds, after which ElevenLabs settles what was said,
/// unless the config says otherwise, and the range it takes.
pub const SILENCE_SECS: f64 = 1.0;
const SILENCE_RANGE: (f64, f64) = (0.3, 3.0);

/// Who serves the session, and so whose key and address it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Direct,
    OpenRouter,
}

pub struct ElevenLabsStt {
    route: Route,
    key: SecretString,
    model: String,
    base: Url,
    /// Seconds of quiet before a stretch is settled.
    silence: f64,
}

impl ElevenLabsStt {
    pub fn new(key: SecretString, model: String, silence: f64) -> Self {
        let base = Url::parse(ELEVENLABS_URL).expect("the ElevenLabs URL is valid");
        Self {
            route: Route::Direct,
            key,
            model,
            base,
            silence: silence.clamp(SILENCE_RANGE.0, SILENCE_RANGE.1),
        }
    }

    /// The same model served by OpenRouter, with its `key`.
    pub fn through_openrouter(key: SecretString, model: String, silence: f64) -> Self {
        let base = Url::parse(OPENROUTER_URL).expect("the OpenRouter URL is valid");
        Self {
            route: Route::OpenRouter,
            base,
            ..Self::new(key, model, silence)
        }
    }

    /// The same at another address, for tests.
    #[cfg(test)]
    fn at(base: Url, key: SecretString, model: String) -> Self {
        Self {
            route: Route::Direct,
            key,
            model,
            base,
            silence: SILENCE_SECS,
        }
    }

    fn request(&self, silence: f64, languages: &Languages) -> Result<Request<()>, SttError> {
        let url = realtime_url(self.route, &self.base, &self.model, silence, languages);
        let mut request = url.as_str().into_client_request().map_err(|error| {
            log::warn!("live transcription has a bad ElevenLabs URL: {error}");
            SttError::Provider
        })?;
        let (header, value) = match self.route {
            Route::Direct => (API_KEY_HEADER, self.key.expose_secret().to_owned()),
            Route::OpenRouter => (
                "authorization",
                format!("Bearer {}", self.key.expose_secret()),
            ),
        };
        let mut value = HeaderValue::from_str(&value).map_err(|_| {
            log::warn!("the live transcription key is not a valid header value");
            SttError::Provider
        })?;
        value.set_sensitive(true);
        request.headers_mut().insert(header, value);
        Ok(request)
    }
}

/// How much sooner than the app's pause ElevenLabs settles words, so they
/// arrive before the app sends.
const SETTLE_AHEAD: f64 = 0.3;

/// The quiet ElevenLabs waits for, for an app that sends after `pause`.
fn silence_for(pause: Duration) -> f64 {
    (pause.as_secs_f64() - SETTLE_AHEAD).clamp(SILENCE_RANGE.0, SILENCE_RANGE.1)
}

impl RealtimeStt for ElevenLabsStt {
    fn open(&self) -> BoxFuture<'_, Result<Session, SttError>> {
        self.open_for(None, Languages::default())
    }

    fn open_for(
        &self,
        pause: Option<Duration>,
        languages: Languages,
    ) -> BoxFuture<'_, Result<Session, SttError>> {
        let silence = pause.map_or(self.silence, silence_for);
        Box::pin(async move {
            // A language ElevenLabs does not take fails the session, so it
            // opens again without one.
            let socket = match self.connect(silence, &languages).await {
                Err(_) if !languages.is_empty() => {
                    log::warn!("live transcription opens again without the user's languages");
                    self.connect(silence, &Languages::default()).await?
                }
                connected => connected?,
            };
            log::info!(
                "live transcription opened; languages={}",
                if languages.is_empty() {
                    "any".to_owned()
                } else {
                    languages.to_string()
                }
            );
            let (audio, chunks) = mpsc::channel(AUDIO_QUEUE);
            let (said, heard) = mpsc::channel(HEARD_QUEUE);
            // Owned by the session: it ends when the text is done, the
            // provider fails, or the caller drops `heard`.
            tokio::spawn(pump(chunks, socket, said));
            Ok(Session { audio, heard })
        })
    }
}

impl ElevenLabsStt {
    /// A socket with its session started.
    async fn connect(&self, silence: f64, languages: &Languages) -> Result<Socket, SttError> {
        let request = self.request(silence, languages)?;
        let opened = timeout(OPEN_TIMEOUT, async {
            let (mut socket, _) = connect_async(request).await.map_err(|error| {
                log::warn!("live transcription did not open: {error}");
                SttError::Provider
            })?;
            started(&mut socket).await?;
            Ok::<_, SttError>(socket)
        })
        .await;

        match opened {
            Ok(opened) => opened,
            Err(_) => {
                log::warn!("live transcription took too long to open");
                Err(SttError::Provider)
            }
        }
    }
}

/// The realtime address on `base` for `model`, taking 16 kHz PCM and
/// settling words where the speaker pauses for `silence` seconds. The
/// user's first language is the one expected, and on Scribe v3 the others
/// are allowed too; without them ElevenLabs guesses, and can hear a quiet
/// room as some language the user never speaks.
fn realtime_url(route: Route, base: &Url, model: &str, silence: f64, languages: &Languages) -> Url {
    // OpenRouter names `scribe_v3_live` as `elevenlabs/scribe-v3-live`.
    let (path, parameter, name) = match route {
        Route::Direct => ("/v1/speech-to-text/realtime", "model_id", model.to_owned()),
        Route::OpenRouter => (
            "/api/alpha/realtime",
            "model",
            format!("elevenlabs/{}", model.replace('_', "-")),
        ),
    };
    let mut url = base.clone();
    url.set_path(path);
    let mut query = url.query_pairs_mut();
    query
        .clear()
        .append_pair(parameter, &name)
        .append_pair("audio_format", &format!("pcm_{TRANSCRIBE_RATE}"))
        .append_pair("commit_strategy", "vad")
        .append_pair("vad_silence_threshold_secs", &format!("{silence:.1}"));

    if let Some(first) = languages.first() {
        query.append_pair("language_code", first.code());

        if model.starts_with("scribe_v3") {
            for other in languages.others() {
                query.append_pair("secondary_languages", other.code());
            }
        }
    }

    drop(query);
    url
}

/// Waits for `session_started`.
async fn started(socket: &mut Socket) -> Result<(), SttError> {
    while let Some(frame) = socket.next().await {
        match frame {
            Ok(Message::Text(text)) => match decode(&text) {
                Incoming::Started => return Ok(()),
                Incoming::Failed { kind, error } => {
                    log::warn!("live transcription did not open: {kind}: {error}");
                    return Err(SttError::Provider);
                }
                _ => {}
            },
            Ok(Message::Close(close)) => {
                log::warn!("live transcription closed as it opened: {close:?}");
                return Err(SttError::Provider);
            }
            Ok(_) => {}
            Err(error) => {
                log::warn!("live transcription did not open: {error}");
                return Err(SttError::Provider);
            }
        }
    }

    log::warn!("live transcription closed as it opened");
    Err(SttError::Provider)
}

#[derive(Serialize)]
struct AudioChunk<'a> {
    message_type: &'static str,
    audio_base_64: &'a str,
    commit: bool,
    sample_rate: u32,
}

/// An `input_audio_chunk` message; `commit` settles everything sent so far.
fn chunk(pcm: &[u8], commit: bool) -> Message {
    let audio = STANDARD.encode(pcm);
    let json = serde_json::to_string(&AudioChunk {
        message_type: "input_audio_chunk",
        audio_base_64: &audio,
        commit,
        sample_rate: TRANSCRIBE_RATE,
    })
    .expect("an audio chunk serializes");
    Message::text(json)
}

#[derive(Deserialize)]
struct Wire {
    message_type: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    warning: Option<String>,
}

/// What a message from ElevenLabs says.
#[derive(Debug, PartialEq, Eq)]
enum Incoming {
    Started,
    Partial(String),
    Committed(String),
    /// One of its error messages: `kind` is the `message_type`.
    Failed {
        kind: String,
        error: String,
    },
    /// Anything else, such as a warning or a message added later.
    Other,
}

fn decode(text: &str) -> Incoming {
    let Ok(wire) = serde_json::from_str::<Wire>(text) else {
        log::debug!(
            "live transcription: an unreadable message of {} bytes",
            text.len()
        );
        return Incoming::Other;
    };

    match wire.message_type.as_str() {
        "session_started" => Incoming::Started,
        "partial_transcript" => Incoming::Partial(wire.text),
        "committed_transcript" => Incoming::Committed(wire.text),
        "warning" => {
            log::info!(
                "live transcription warning: {}",
                wire.warning.unwrap_or_default()
            );
            Incoming::Other
        }
        _ => match wire.error {
            Some(error) => Incoming::Failed {
                kind: wire.message_type,
                error,
            },
            None => {
                log::info!("live transcription: a {} message", wire.message_type);
                Incoming::Other
            }
        },
    }
}

/// `text` as it follows `settled`: trimmed, after a space unless it comes
/// first. Empty when there is nothing to say.
fn after(settled: &str, text: &str) -> String {
    let text = text.trim();

    if text.is_empty() || settled.is_empty() {
        text.to_owned()
    } else {
        format!(" {text}")
    }
}

/// What has been heard: the settled words, sent as `Heard::Delta`s that add
/// up to `settled`, and the words that may still change.
#[derive(Default)]
struct Transcript {
    settled: String,
    partial: String,
    /// How many words that may still change, and settled stretches,
    /// ElevenLabs sent, for the log.
    partials: u32,
    commits: u32,
}

impl Transcript {
    /// Settles the words that may still change, as the last words heard.
    fn settle(&mut self) -> Option<Heard> {
        let text = std::mem::take(&mut self.partial);
        self.commit(&text)
    }

    /// Settles `text`; a `Delta` drops the words that may still change, and
    /// with nothing to settle an empty `Partial` does.
    fn commit(&mut self, text: &str) -> Option<Heard> {
        self.commits += 1;
        let had_partial = !self.partial.is_empty();
        self.partial.clear();
        let words = after(&self.settled, text);

        if words.is_empty() {
            return had_partial.then(|| Heard::Partial(String::new()));
        }

        self.settled.push_str(&words);
        Some(Heard::Delta(words))
    }

    fn partial(&mut self, text: &str) -> Option<Heard> {
        self.partials += 1;
        let words = after(&self.settled, text);

        if words == self.partial {
            return None;
        }

        self.partial.clone_from(&words);
        Some(Heard::Partial(words))
    }
}

/// How `pump` stops.
enum End {
    /// All the words are in.
    Done,
    /// The provider failed; the caller hears it.
    Failed,
    /// Nobody listens any more.
    Gone,
}

/// Moves audio to ElevenLabs and words back, then closes the socket.
async fn pump(
    chunks: Receiver<Vec<u8>>,
    mut socket: Socket,
    said: Sender<Result<Heard, SttError>>,
) {
    let mut heard = Transcript::default();
    let end = run(chunks, &mut socket, &said, &mut heard).await;
    log::info!(
        "live transcription: ElevenLabs sent {} partial and {} committed transcripts",
        heard.partials,
        heard.commits
    );

    match end {
        End::Done => {
            if let Some(last) = heard.settle() {
                let _ = said.send(Ok(last)).await;
            }
            // Nobody may be left to read it; then it is not needed.
            let _ = said.send(Ok(Heard::Done(heard.settled))).await;
        }
        End::Failed => {
            let _ = said.send(Err(SttError::Provider)).await;
        }
        End::Gone => {}
    }

    let _ = timeout(CLOSE_WAIT, socket.close(None)).await;
}

async fn run(
    mut chunks: Receiver<Vec<u8>>,
    socket: &mut Socket,
    said: &Sender<Result<Heard, SttError>>,
    heard: &mut Transcript,
) -> End {
    let mut open = true;
    let mut sent_any = false;
    // When the audio ended, for `DONE_WAIT`.
    let mut ended_at: Option<Instant> = None;
    // When the words are taken as all in: `SETTLE_QUIET` after a commit
    // that came once the audio ended, unless more words follow.
    let mut settle_at: Option<Instant> = None;

    loop {
        let wait = ended_at.map_or(DONE_WAIT, |at| DONE_WAIT.saturating_sub(at.elapsed()));
        let quiet = settle_at.unwrap_or_else(Instant::now);
        tokio::select! {
            chunk_in = chunks.recv(), if open => match chunk_in {
                Some(pcm) => {
                    if pcm.is_empty() {
                        continue;
                    }
                    sent_any = true;

                    for part in pcm.chunks(MAX_CHUNK_BYTES) {
                        if let Err(error) = socket.send(chunk(part, false)).await {
                            // Why it ended comes from the socket.
                            log::debug!("live transcription stopped taking audio: {error}");
                            open = false;
                            ended_at = Some(Instant::now());
                            break;
                        }
                    }
                }
                None => {
                    open = false;

                    if !sent_any {
                        return End::Done;
                    }

                    // A commit that settled words just before may not have
                    // covered the end, so the rest is committed anyway.
                    if let Err(error) = socket.send(chunk(&[], true)).await {
                        log::debug!("live transcription ended before its audio: {error}");
                    }
                    ended_at = Some(Instant::now());
                }
            },
            frame = socket.next() => {
                let text = match frame {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(close))) => {
                        if ended_at.is_some() {
                            return End::Done;
                        }

                        log::warn!("live transcription closed early: {close:?}");
                        return End::Failed;
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => {
                        log::warn!("live transcription failed: {error}");
                        return End::Failed;
                    }
                    None => {
                        if ended_at.is_some() {
                            return End::Done;
                        }

                        log::warn!("live transcription ended without its text");
                        return End::Failed;
                    }
                };
                let news = match decode(&text) {
                    Incoming::Partial(words) => {
                        // More is coming.
                        settle_at = None;
                        heard.partial(&words)
                    }
                    Incoming::Committed(words) => {
                        if ended_at.is_some() {
                            settle_at = Some(Instant::now() + SETTLE_QUIET);
                        }

                        heard.commit(&words)
                    }
                    // Nothing was left to settle when the audio ended.
                    Incoming::Failed { kind, .. }
                        if ended_at.is_some()
                            && matches!(
                                kind.as_str(),
                                "commit_throttled" | "insufficient_audio_activity"
                            ) =>
                    {
                        log::info!("live transcription: {kind} once the audio ended");
                        return End::Done;
                    }
                    Incoming::Failed { kind, error } => {
                        log::warn!("live transcription failed: {kind}: {error}");
                        return End::Failed;
                    }
                    Incoming::Started | Incoming::Other => None,
                };

                if let Some(news) = news
                    && said.send(Ok(news)).await.is_err()
                {
                    return End::Gone;
                }
            },
            () = sleep_until(quiet), if settle_at.is_some() => return End::Done,
            () = sleep(wait), if ended_at.is_some() => {
                log::info!("live transcription did not settle its last words in time");
                return End::Done;
            },
            () = said.closed() => return End::Gone,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/voice_stt_elevenlabs.rs"]
mod tests;
