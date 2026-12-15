//! OpenAI Realtime as a live engine: one websocket per session, text out
//! only, the server's voice activity detection deciding when the user is
//! done, and function calls for the Mac.
//!
//! The key goes in the `Authorization` header, never in a URL or a log.
//! Audio goes up as base64 24 kHz PCM in `input_audio_buffer.append`; the
//! model's words come back as `response.output_text.delta`, its calls as
//! `response.function_call_arguments.done`, and each result goes back as a
//! `function_call_output` item followed by `response.create` once no reply
//! is running.

use super::{BrainError, BrainEvent, BrainSession, CallResult, RealtimeBrain, Setup, to_24k};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{SinkExt, StreamExt, future::BoxFuture};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    net::TcpStream,
    sync::mpsc::{self, Receiver, Sender},
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use url::Url;

const OPENAI_URL: &str = "wss://api.openai.com";
/// How long OpenAI may take to open a session.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Model that writes down what the user said, for the chat and the app.
const TRANSCRIPTION_MODEL: &str = "gpt-4o-mini-transcribe";
const AUDIO_QUEUE: usize = 128;
const EVENT_QUEUE: usize = 256;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct OpenAiRealtime {
    key: SecretString,
    model: String,
    base: Url,
}

impl OpenAiRealtime {
    pub fn new(key: SecretString, model: String) -> Self {
        let base = Url::parse(OPENAI_URL).expect("the OpenAI URL is valid");
        Self { key, model, base }
    }

    /// The same at another address, for tests.
    #[cfg(test)]
    pub(super) fn at(base: Url, key: SecretString, model: String) -> Self {
        Self { key, model, base }
    }
}

impl RealtimeBrain for OpenAiRealtime {
    fn open(&self, setup: Setup) -> BoxFuture<'_, Result<BrainSession, BrainError>> {
        Box::pin(async move {
            let mut url = self.base.clone();
            url.set_path("/v1/realtime");
            url.query_pairs_mut()
                .clear()
                .append_pair("model", &self.model);
            let mut request = url.as_str().into_client_request().map_err(|error| {
                log::warn!("OpenAI Realtime has a bad URL: {error}");
                BrainError::Provider
            })?;
            let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.key.expose_secret()))
                .map_err(|_| {
                log::warn!("[live] openai_key is not a valid header value");
                BrainError::Provider
            })?;
            auth.set_sensitive(true);
            request.headers_mut().insert("Authorization", auth);

            let mut socket = match timeout(OPEN_TIMEOUT, connect_async(request)).await {
                Ok(Ok((socket, _))) => socket,
                Ok(Err(error)) => {
                    log::warn!("OpenAI Realtime did not open: {error}");
                    return Err(BrainError::Provider);
                }
                Err(_) => {
                    log::warn!("OpenAI Realtime took too long to open");
                    return Err(BrainError::Provider);
                }
            };
            socket
                .send(Message::text(session_update(&setup).to_string()))
                .await
                .map_err(|error| {
                    log::warn!("OpenAI Realtime refused the session: {error}");
                    BrainError::Provider
                })?;

            let (audio, chunks) = mpsc::channel(AUDIO_QUEUE);
            let (results, answers) = mpsc::channel(16);
            let (say, events) = mpsc::channel(EVENT_QUEUE);
            tokio::spawn(pump(socket, chunks, answers, say));
            Ok(BrainSession {
                audio,
                results,
                events,
            })
        })
    }
}

/// The session's settings: text out, 24 kHz PCM in, the server deciding
/// turns after `pause` of quiet and stopping a reply when the user talks.
pub(super) fn session_update(setup: &Setup) -> Value {
    let tools: Vec<Value> = setup
        .tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
            })
        })
        .collect();
    let silence = u64::try_from(setup.pause.as_millis()).unwrap_or(u64::MAX);
    json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "output_modalities": ["text"],
            "instructions": setup.instructions,
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": 24000 },
                    "transcription": { "model": TRANSCRIPTION_MODEL },
                    "turn_detection": {
                        "type": "server_vad",
                        "silence_duration_ms": silence,
                        "create_response": true,
                        "interrupt_response": true,
                    },
                },
            },
            "tools": tools,
            "tool_choice": "auto",
        },
    })
}

/// Moves audio and results up and the engine's events down until either
/// side ends.
async fn pump(
    mut socket: Socket,
    mut chunks: Receiver<Vec<u8>>,
    mut answers: Receiver<CallResult>,
    say: Sender<BrainEvent>,
) {
    // A reply is being written: a new one waits for it to end.
    let mut replying = false;
    // Results went in since the last reply started: the model goes on once it can.
    let mut owed = false;

    loop {
        let outgoing = tokio::select! {
            chunk = chunks.recv() => match chunk {
                Some(pcm) => vec![json!({
                    "type": "input_audio_buffer.append",
                    "audio": STANDARD.encode(to_24k(&pcm)),
                })],
                // The caller went: the session ends.
                None => break,
            },
            answer = answers.recv() => match answer {
                Some(CallResult { id, output }) => {
                    let mut out = vec![json!({
                        "type": "conversation.item.create",
                        "item": { "type": "function_call_output", "call_id": id, "output": output },
                    })];

                    if replying {
                        owed = true;
                    } else {
                        out.push(json!({ "type": "response.create" }));
                        replying = true;
                    }

                    out
                }
                None => break,
            },
            frame = socket.next() => {
                let text = match frame {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None => {
                        let _ = say.send(BrainEvent::Failed("the engine closed".into())).await;
                        break;
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => {
                        log::warn!("OpenAI Realtime broke: {error}");
                        let _ = say.send(BrainEvent::Failed("the engine broke".into())).await;
                        break;
                    }
                };
                let mut out = Vec::new();

                match decode(&text) {
                    Incoming::ReplyStarted => replying = true,
                    Incoming::ReplyDone => {
                        replying = false;

                        if std::mem::take(&mut owed) {
                            out.push(json!({ "type": "response.create" }));
                            replying = true;
                        }

                        if say.send(BrainEvent::ReplyDone).await.is_err() {
                            break;
                        }
                    }
                    Incoming::Event(event) => {
                        let failed = matches!(event, BrainEvent::Failed(_));

                        if say.send(event).await.is_err() || failed {
                            break;
                        }
                    }
                    Incoming::Other => {}
                }

                out
            }
        };

        for message in outgoing {
            if socket
                .send(Message::text(message.to_string()))
                .await
                .is_err()
            {
                let _ = say
                    .send(BrainEvent::Failed("the engine broke".into()))
                    .await;
                return;
            }
        }
    }

    let _ = socket.close(None).await;
}

#[derive(Deserialize)]
struct Wire {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    delta: String,
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    call_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
    #[serde(default)]
    error: Option<WireError>,
}

#[derive(Deserialize)]
struct WireError {
    #[serde(default)]
    code: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

/// What a message from OpenAI says.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Incoming {
    ReplyStarted,
    ReplyDone,
    Event(BrainEvent),
    Other,
}

pub(super) fn decode(text: &str) -> Incoming {
    let Ok(wire) = serde_json::from_str::<Wire>(text) else {
        return Incoming::Other;
    };

    match wire.kind.as_str() {
        "response.created" => Incoming::ReplyStarted,
        "response.done" => Incoming::ReplyDone,
        "response.output_text.delta" | "response.text.delta" => {
            Incoming::Event(BrainEvent::Text(wire.delta))
        }
        "conversation.item.input_audio_transcription.completed" => {
            Incoming::Event(BrainEvent::Heard(wire.transcript))
        }
        "input_audio_buffer.speech_started" => Incoming::Event(BrainEvent::SpeechStarted),
        "response.function_call_arguments.done" => Incoming::Event(BrainEvent::Call {
            id: wire.call_id,
            name: wire.name,
            arguments: wire.arguments,
        }),
        "error" => {
            // Its message can echo what was sent; only the code is kept. Most
            // errors leave the session open, and one that does not closes it.
            let error = wire.error.as_ref();
            let code = error
                .and_then(|e| e.code.clone().or_else(|| e.kind.clone()))
                .unwrap_or_else(|| "unknown".to_owned());
            log::warn!("OpenAI Realtime error: {code}");
            Incoming::Other
        }
        _ => Incoming::Other,
    }
}
