//! The connection to the Thingy server (`Thingy`), the runs it streams,
//! linking to a phone and the local copy of chats.

mod client;
mod location;
mod phone;
mod run;
mod sync;

pub use client::{Notices, Setup, Thingy};
pub use location::{Fix, LastReport, LocateReason};
pub use phone::{LinkView, qr_svg};
pub use run::{
    Asking, BarEvent, DataImage, Decision, Failure, Field, FileUpload, Listener, LiveAsk, Retried,
    RunSink, SavedPrompt, Sent, chat_id, image_uris, session_uuid, uploads,
};
pub use sync::{Changed, Chats, SyncStatus, ToolDetails, follow};

use std::time::SystemTime;

/// `at` in milliseconds since the Unix epoch, as the bar's page reads times.
/// A time before the epoch reads as the epoch.
pub fn epoch_ms(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}
