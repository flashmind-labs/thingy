//! Opt-in Honcho v3 memory backend client, wire types, and [`HonchoMemoryProvider`].

mod client;
mod provider;
mod types;

pub use client::HonchoClient;
pub use provider::HonchoMemoryProvider;
pub use types::{
    ASSISTANT_PEER_ID, HONCHO_MAX_BATCH_ITEMS, HONCHO_MAX_MESSAGE_CHARS, HonchoConfig,
    USER_PEER_ID, chat_from_session_id, chunk_message_content, peer_id_for_scope,
    scope_from_peer_id, session_id_for_chat, session_id_for_chat_epoch, workspace_id_for,
};
