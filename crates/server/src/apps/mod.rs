//! The curated app list, its Composio connections and the OAuth MCP servers.
//! Errors reaching the client never carry provider bodies or keys.

mod catalog;
mod composio;
pub(crate) use catalog::{CATALOG, CatalogApp, catalog_app, read};
pub use composio::{Composio, ComposioSettings};
pub(crate) use composio::{
    TOOLS_TIMEOUT, connect_url, connected_accounts, connected_slugs, internal, mcp_app, tool_hint,
    toolkit_name, valid_slug,
};

pub(crate) mod email;
pub mod feeds;
pub mod grants;
pub mod permissions;

pub(crate) mod bound;
pub(crate) mod cloudflare;
pub(crate) mod custom_mcp;
pub(crate) mod kept;
pub(crate) mod markdown;
pub mod mcp;
pub(crate) mod onepassword;
pub(crate) mod rayfish;
pub(crate) mod shelf;
pub(crate) mod tailscale;
pub mod telegram;

use crate::apps::permissions::Acts;
