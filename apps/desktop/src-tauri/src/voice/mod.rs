//! Live voice in the Tauri app: the core's (`thingy_desktop_core::voice`),
//! with the avatar's window and the `Shell` its windows answer through.

pub(crate) mod avatar;
mod shell;

pub(crate) use shell::AppShell;
pub(crate) use thingy_desktop_core::voice::{
    Answered, LIVE_ENABLED, NoticeCard, Voice, Waiting, audio, event, hotkey, news,
};
