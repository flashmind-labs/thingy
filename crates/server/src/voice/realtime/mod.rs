//! Live engines where one realtime model hears the user and answers, in
//! text, calling tools to drive the Mac (`LiveTalk`). The default engine,
//! ElevenLabs words with the server's model, does not live here: it is
//! `Dictate` and the planner.

mod openai;

pub use openai::OpenAiRealtime;

use crate::protocol::{LiveEngine, LiveEngineInfo};
use futures::future::BoxFuture;
use secrecy::SecretString;
use serde::Deserialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc::{Receiver, Sender};

/// The realtime model OpenAI's engine runs on unless the config says.
pub const OPENAI_REALTIME_MODEL: &str = "gpt-realtime";

/// The optional live engines, from the server config's `[live]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LiveConfig {
    /// Turns on the OpenAI Realtime engine.
    pub openai_key: Option<SecretString>,
    pub openai_realtime_model: String,
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            openai_key: None,
            openai_realtime_model: OPENAI_REALTIME_MODEL.to_owned(),
        }
    }
}

/// A function the model may call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// A JSON schema of its arguments.
    pub parameters: Value,
}

/// How a session starts.
#[derive(Debug, Clone)]
pub struct Setup {
    pub instructions: String,
    pub tools: Vec<ToolSpec>,
    /// Quiet after which the user is done talking.
    pub pause: Duration,
}

/// What the engine says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrainEvent {
    /// What the user said, settled.
    Heard(String),
    /// The user started talking: a reply going on stops.
    SpeechStarted,
    /// More of the reply.
    Text(String),
    /// A function call, with its arguments as JSON text.
    Call {
        id: String,
        name: String,
        arguments: String,
    },
    /// A reply ended.
    ReplyDone,
    /// The engine failed; the session is over. Only the kind is kept.
    Failed(String),
}

/// A call's result, for the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResult {
    pub id: String,
    pub output: String,
}

/// One open session: 16 kHz mono 16-bit PCM goes into `audio` (drop it to
/// end), call results into `results`, and the engine speaks on `events`.
pub struct BrainSession {
    pub audio: Sender<Vec<u8>>,
    pub results: Sender<CallResult>,
    pub events: Receiver<BrainEvent>,
}

#[derive(Debug, thiserror::Error)]
pub enum BrainError {
    #[error("the live engine is not set up on this server")]
    Unavailable,
    #[error("the live engine failed")]
    Provider,
}

/// A model that hears and answers live.
pub trait RealtimeBrain: Send + Sync {
    fn open(&self, setup: Setup) -> BoxFuture<'_, Result<BrainSession, BrainError>>;
}

/// The engines the server has.
#[derive(Clone, Default)]
pub struct Brains {
    pub openai: Option<Arc<dyn RealtimeBrain>>,
}

impl Brains {
    /// The engines set up from `config`.
    pub fn from_config(config: &LiveConfig) -> Self {
        Self {
            openai: config.openai_key.clone().map(|key| {
                Arc::new(OpenAiRealtime::new(
                    key,
                    config.openai_realtime_model.clone(),
                )) as Arc<dyn RealtimeBrain>
            }),
        }
    }

    pub fn get(&self, engine: LiveEngine) -> Option<&Arc<dyn RealtimeBrain>> {
        match engine {
            LiveEngine::OpenaiRealtime => self.openai.as_ref(),
            LiveEngine::ElevenLabs | LiveEngine::Unknown => None,
        }
    }

    /// Every engine, with whether it is set up. `words` says whether the
    /// server hears live words, which the default engine needs.
    pub fn infos(&self, words: bool) -> Vec<LiveEngineInfo> {
        let info = |engine, name: &str, configured, hint: &str| LiveEngineInfo {
            engine,
            name: name.to_owned(),
            configured,
            hint: if configured {
                String::new()
            } else {
                hint.to_owned()
            },
        };
        vec![
            info(
                LiveEngine::ElevenLabs,
                "ElevenLabs + server model",
                words,
                "Needs an ElevenLabs or Mistral key on the server",
            ),
            info(
                LiveEngine::OpenaiRealtime,
                "OpenAI Realtime",
                self.openai.is_some(),
                "Needs an OpenAI key on the server",
            ),
        ]
    }
}

/// 16 kHz mono 16-bit PCM as 24 kHz, by linear steps between samples.
pub fn to_24k(pcm: &[u8]) -> Vec<u8> {
    let samples: Vec<i16> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s))
        .collect();

    if samples.is_empty() {
        return Vec::new();
    }

    let out_len = samples.len() * 3 / 2;
    let mut out = Vec::with_capacity(out_len * 2);

    for i in 0..out_len {
        // Output sample i sits at 2i/3 input samples.
        let at = i * 2;
        let (whole, part) = (at / 3, at % 3);
        let a = f32::from(samples[whole]);
        let b = f32::from(*samples.get(whole + 1).unwrap_or(&samples[whole]));
        // Between two i16 samples, so it fits.
        let value = (a + (b - a) * part as f32 / 3.0).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }

    out
}

#[cfg(test)]
pub mod fake {
    //! An engine that plays a script: each step waits for audio, a call's
    //! result, or nothing, then says its events.

    use super::*;
    use std::sync::Mutex;
    use tokio::sync::mpsc;

    /// One step of the script.
    pub enum Step {
        /// Waits for the next audio chunk.
        Audio,
        /// Waits for the next call result, recorded.
        Result,
        Say(BrainEvent),
    }

    #[derive(Default)]
    pub struct Scripted {
        script: Mutex<Vec<Step>>,
        pub results: Arc<Mutex<Vec<CallResult>>>,
        pub setups: Mutex<Vec<Setup>>,
    }

    impl Scripted {
        pub fn new(script: Vec<Step>) -> Self {
            Self {
                script: Mutex::new(script),
                ..Self::default()
            }
        }
    }

    impl RealtimeBrain for Scripted {
        fn open(&self, setup: Setup) -> BoxFuture<'_, Result<BrainSession, BrainError>> {
            self.setups.lock().expect("not poisoned").push(setup);
            let script = std::mem::take(&mut *self.script.lock().expect("not poisoned"));
            let record = self.results.clone();
            Box::pin(async move {
                let (audio, mut chunks) = mpsc::channel(64);
                let (results, mut answers) = mpsc::channel(16);
                let (say, events) = mpsc::channel(64);
                tokio::spawn(async move {
                    for step in script {
                        match step {
                            Step::Audio => {
                                if chunks.recv().await.is_none() {
                                    return;
                                }
                            }
                            Step::Result => match answers.recv().await {
                                Some(result) => record.lock().expect("not poisoned").push(result),
                                None => return,
                            },
                            Step::Say(event) => {
                                if say.send(event).await.is_err() {
                                    return;
                                }
                            }
                        }
                    }

                    // Holds the session open until the caller goes.
                    while chunks.recv().await.is_some() {}
                });
                Ok(BrainSession {
                    audio,
                    results,
                    events,
                })
            })
        }
    }
}

#[cfg(test)]
#[path = "../../tests/voice_realtime.rs"]
mod tests;
