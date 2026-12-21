//! The curated app list (built-in OAuth MCP apps such as Fastmail).

use crate::{apps::permissions::Acts, protocol::AppKind};

/// One entry of the curated list.
pub(crate) struct CatalogApp {
    pub(crate) slug: &'static str,
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) kind: AppKind,
    /// Curated tool metadata for catalog apps.
    pub(crate) tools: &'static [PickedTool],
}

/// A curated tool and whether it acts.
pub(crate) struct PickedTool {
    pub(crate) slug: &'static str,
    pub(crate) acts: Acts,
    pub(crate) over_hints: bool,
}

pub(crate) const fn read(slug: &'static str) -> PickedTool {
    PickedTool {
        slug,
        acts: Acts::Never,
        over_hints: false,
    }
}

/// Built-in curated apps. Other services connect as custom MCP servers.
pub(crate) const CATALOG: &[CatalogApp] = &[CatalogApp {
    slug: "fastmail",
    name: "Fastmail",
    description: "Email, contacts and calendar",
    kind: AppKind::Fastmail {},
    tools: &[],
}];

pub(crate) fn catalog_app(slug: &str) -> Option<&'static CatalogApp> {
    CATALOG.iter().find(|app| app.slug == slug)
}
