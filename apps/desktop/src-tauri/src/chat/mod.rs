//! Chats: their history, sessions, approvals and files, and
//! how replies show (Markdown, cards, products, tool step labels).

pub(crate) mod approvals;
pub(crate) mod browser;
pub(crate) mod clipboard;
pub(crate) mod dictation;
pub(crate) mod files;
pub(crate) mod highlights;
pub(crate) mod phone_speech;
pub(crate) mod photos;
pub(crate) mod sessions;
pub(crate) mod shares;

pub(crate) use thingy_desktop_core::chat::{history, markdown};
