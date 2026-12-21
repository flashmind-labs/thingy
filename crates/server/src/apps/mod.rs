//! The curated app list and the OAuth MCP servers (Fastmail and custom MCPs).
//! Errors reaching the client never carry provider bodies or keys.

mod catalog;
pub(crate) use catalog::{CATALOG, CatalogApp, catalog_app, read};

pub(crate) mod email;
pub mod feeds;
pub mod grants;
pub mod permissions;

pub(crate) mod bound;
pub(crate) mod custom_mcp;
pub(crate) mod kept;
pub(crate) mod markdown;
pub mod mcp;
pub(crate) mod shelf;

use crate::protocol::{ApiError, AppKind};

/// Checks that `slug` is an app connected over MCP OAuth.
pub(crate) fn mcp_app(slug: &str) -> Result<(), ApiError> {
    match catalog_app(slug) {
        Some(app) if app.kind == (AppKind::Fastmail {}) => Ok(()),
        Some(_) => Err(ApiError::bad_request(
            "This app connects as a custom MCP server.",
        )),
        None => Err(ApiError::bad_request("unknown app")),
    }
}

/// Logs a provider failure and hides it from the client.
pub(crate) fn internal(what: &'static str) -> impl Fn(anyhow::Error) -> ApiError {
    move |error| {
        log::warn!("apps: unable to {what}: {error:#}");
        ApiError::Internal {}
    }
}
