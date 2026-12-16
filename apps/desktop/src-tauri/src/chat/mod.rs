//! Chats: their history, sessions, group chats, approvals and files, and
//! how replies show (Markdown, cards, products, tool step labels).

pub(crate) mod approvals;
pub(crate) mod clipboard;
pub(crate) mod dictation;
pub(crate) mod files;
pub(crate) mod groups;
pub(crate) mod sessions;

pub(crate) use thingy_desktop_core::chat::{cards, history, markdown, products};
