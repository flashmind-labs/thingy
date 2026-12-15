//! Voice notes for a user: notices read out and spoken replies transcribed.

use super::App;
use crate::{
    account::user::User,
    agent::decision::Criteria,
    protocol::{ApiError, Upload, UtteranceCheck, VoiceNote},
    voice::stt::{Languages, Session, SttError},
    voice::{self, VoiceError},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Live transcriptions the whole server runs at once.
const MAX_LIVE: usize = 16;
/// Live transcriptions one user runs at once.
const MAX_LIVE_PER_USER: usize = 2;

/// The name and type a voice note's audio goes out under.
const NOTE_NAME: &str = "voice-note.mp3";
const NOTE_TYPE: &str = "audio/mpeg";

const ADDRESSED: &str = "addressed";
const ADDRESSED_QUESTION: &str = "Are these words, said so far, meant for the assistant rather than \
someone else in the room or the user thinking aloud?";
const ADDRESSED_CRITERIA: Criteria = Criteria {
    yes: "A request, question or instruction for the assistant, such as opening an app, finding, \
clicking, typing or asking about something",
    no: "Talk to another person, a phone call, reading text aloud, filler words or thinking aloud",
};
const COMPLETE: &str = "complete";
const COMPLETE_QUESTION: &str = "Are these words, said so far while the user is still talking, \
already a whole request the assistant could start on now, so that what may follow would only add \
detail?";
const COMPLETE_CRITERIA: Criteria = Criteria {
    yes: "A whole request: \"open Safari\", \"what is on my calendar today\", \"click the blue \
button\", \"reply to Anna that I am late\"",
    no: "Cut off mid-sentence or missing what it is about: \"open the\", \"send an email to\", \
\"can you\", \"I want to\", or a request whose next words would likely change it",
};

impl App {
    /// How likely the words said so far are addressed to Thingy and a whole
    /// request already. Both 0 without Jev or when it fails.
    pub async fn check_utterance(&self, text: &str) -> UtteranceCheck {
        let unsure = UtteranceCheck {
            addressed: 0.0,
            complete: 0.0,
        };
        let Some(decision) = self.decision() else {
            return unsure;
        };

        if text.trim().is_empty() {
            return unsure;
        }

        let state = format!(
            "The user is talking to Thingy, their voice assistant that can use their Mac, and \
             has not finished. Words heard so far: {text}"
        );
        let questions = [
            (ADDRESSED, ADDRESSED_QUESTION, &ADDRESSED_CRITERIA),
            (COMPLETE, COMPLETE_QUESTION, &COMPLETE_CRITERIA),
        ];

        match decision.probabilities(&state, &questions).await {
            Ok(answers) => UtteranceCheck {
                addressed: answers.get(ADDRESSED).copied().unwrap_or(0.0),
                complete: answers.get(COMPLETE).copied().unwrap_or(0.0),
            },
            Err(error) => {
                log::warn!("checking an utterance failed: {error:#}");
                unsure
            }
        }
    }

    /// `title` and `body` rewritten for listening and spoken.
    pub async fn speak_notice(
        &self,
        user: &User,
        title: &str,
        body: &str,
    ) -> Result<VoiceNote, ApiError> {
        let text = voice::spoken_text(&self.generator(user.id()), title, body).await;

        if text.is_empty() {
            return Err(ApiError::bad_request("nothing to say"));
        }

        let audio = self.voice.speak(user.id(), &text).await.map_err(refused)?;
        Ok(VoiceNote {
            text,
            audio: Upload {
                name: NOTE_NAME.to_owned(),
                mime: NOTE_TYPE.to_owned(),
                data: audio,
            },
        })
    }

    /// A line of live mode spoken as it is.
    pub async fn say(&self, user: &User, text: &str) -> Result<VoiceNote, ApiError> {
        let text = text.trim();

        if text.is_empty() {
            return Err(ApiError::bad_request("nothing to say"));
        }

        let audio = self.voice.say(user.id(), text).await.map_err(refused)?;
        Ok(VoiceNote {
            text: text.to_owned(),
            audio: Upload {
                name: NOTE_NAME.to_owned(),
                mime: NOTE_TYPE.to_owned(),
                data: audio.as_ref().clone(),
            },
        })
    }

    /// What the user said in `audio`.
    pub async fn transcribe(&self, user: &User, audio: &Upload) -> Result<String, ApiError> {
        self.voice
            .transcribe(user.id(), audio)
            .await
            .map_err(refused)
    }
}

/// The live transcriptions running, server-wide and per user.
pub(super) struct LiveSlots {
    all: Arc<Semaphore>,
    users: Arc<Mutex<HashMap<String, usize>>>,
}

impl Default for LiveSlots {
    fn default() -> Self {
        Self {
            all: Arc::new(Semaphore::new(MAX_LIVE)),
            users: Arc::default(),
        }
    }
}

impl LiveSlots {
    /// A slot for `user`, unless the server or the user is at the limit.
    pub(super) fn take(&self, user: &str) -> Option<LiveSlot> {
        let all = self.all.clone().try_acquire_owned().ok()?;
        let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);
        let running = users.entry(user.to_owned()).or_default();

        if *running >= MAX_LIVE_PER_USER {
            return None;
        }
        *running += 1;
        Some(LiveSlot {
            _all: all,
            users: self.users.clone(),
            user: user.to_owned(),
        })
    }
}

/// One running live transcription's place, given back when dropped.
pub(super) struct LiveSlot {
    _all: OwnedSemaphorePermit,
    users: Arc<Mutex<HashMap<String, usize>>>,
    user: String,
}

impl Drop for LiveSlot {
    fn drop(&mut self) {
        let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(running) = users.get_mut(&self.user) {
            *running = running.saturating_sub(1);

            if *running == 0 {
                users.remove(&self.user);
            }
        }
    }
}

/// A live transcription, and the slot it holds until dropped.
pub struct LiveTranscription {
    pub session: Session,
    /// The languages the user speaks, to tell their words from noise.
    pub languages: Languages,
    _slot: LiveSlot,
}

impl App {
    /// Starts a live transcription for `user` when the server has one and a slot is free.
    /// `pause` is how long the app waits before it sends what was said, when it says, and
    /// `languages` the ones the user speaks.
    pub async fn transcribe_live(
        &self,
        user: &str,
        pause: Option<Duration>,
        languages: Languages,
    ) -> Result<LiveTranscription, SttError> {
        let slot = self.live_transcriptions.take(user).ok_or(SttError::Busy)?;
        let session = self.realtime.open_for(pause, languages.clone()).await?;
        Ok(LiveTranscription {
            session,
            languages,
            _slot: slot,
        })
    }
}

/// What the app is told about a failed voice call.
fn refused(error: VoiceError) -> ApiError {
    match error {
        VoiceError::RateLimited | VoiceError::BadAudio | VoiceError::Silent => {
            ApiError::bad_request(error.to_string())
        }
        VoiceError::Busy | VoiceError::Provider => ApiError::Internal {},
    }
}

#[cfg(test)]
#[path = "../tests/app_voice.rs"]
mod tests;
