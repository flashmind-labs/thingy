//! Voice notes: notices spoken and spoken replies transcribed. Keys and upstream bodies never reach clients.

mod speech;
pub(crate) use speech::GEORGE;
pub use speech::{SpeechPick, Voice, VoiceConfig, VoiceError, spoken_text};

pub mod filler;
pub mod realtime;
pub mod scribe;
pub mod stt;
