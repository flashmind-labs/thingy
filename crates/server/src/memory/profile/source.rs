//! What a profile is read from: dedicated mail and calendar readers, or any other connected
//! app or added MCP server with read-only tools.

use crate::{
    apps::{
        catalog_app, cloudflare,
        custom_mcp::is_custom,
        feeds::mail::Mailbox,
        mcp::{CLOUDFLARE, FASTMAIL},
        permissions::ToolApp,
        telegram::TELEGRAM,
        toolkit_name, valid_slug,
    },
    store::McpServerRow,
};
use std::{collections::HashSet, fmt};

/// One dedicated mailbox or calendar source read in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Mail(Mailbox),
    Calendar(Calendar),
}

/// A calendar the user can connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Calendar {
    Google,
    Outlook,
    Fastmail,
}

impl Source {
    pub(super) const ALL: [Source; 6] = [
        Source::Mail(Mailbox::Gmail),
        Source::Mail(Mailbox::Outlook),
        Source::Mail(Mailbox::Fastmail),
        Source::Calendar(Calendar::Google),
        Source::Calendar(Calendar::Outlook),
        Source::Calendar(Calendar::Fastmail),
    ];

    pub(super) const ALL_KEYS: [&'static str; 6] = [
        "gmail",
        "outlook",
        "fastmail",
        "googlecalendar",
        "outlook-calendar",
        "fastmail-calendar",
    ];

    /// How the user knows it.
    pub fn name(self) -> &'static str {
        match self {
            Source::Mail(mailbox) => mailbox.name(),
            Source::Calendar(Calendar::Google) => "Google Calendar",
            Source::Calendar(Calendar::Outlook) => "Outlook calendar",
            Source::Calendar(Calendar::Fastmail) => "Fastmail calendar",
        }
    }

    /// The key of its read in the store.
    pub fn key(self) -> &'static str {
        match self {
            Source::Mail(mailbox) => Into::<&'static str>::into(mailbox),
            Source::Calendar(Calendar::Google) => "googlecalendar",
            Source::Calendar(Calendar::Outlook) => "outlook-calendar",
            Source::Calendar(Calendar::Fastmail) => "fastmail-calendar",
        }
    }

    /// What connecting the app `slug` lets the dedicated pass read.
    pub fn from_slug(slug: &str) -> &'static [Source] {
        match slug {
            "gmail" => &[Source::Mail(Mailbox::Gmail)],
            "googlecalendar" => &[Source::Calendar(Calendar::Google)],
            "outlook" => &[
                Source::Mail(Mailbox::Outlook),
                Source::Calendar(Calendar::Outlook),
            ],
            FASTMAIL => &[
                Source::Mail(Mailbox::Fastmail),
                Source::Calendar(Calendar::Fastmail),
            ],
            _ => &[],
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// Normalized identifier of a non-dedicated connected app or added MCP server (`mcp_*`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServiceSlug(String);

impl ServiceSlug {
    pub fn new(raw: &str) -> Option<Self> {
        let slug = raw.trim().to_ascii_lowercase();

        if slug.is_empty() || !Source::from_slug(&slug).is_empty() {
            return None;
        }

        let accepted = is_custom(&slug)
            || slug == TELEGRAM
            || slug == CLOUDFLARE
            || slug == cloudflare::ASSISTANT
            || catalog_app(&slug).is_some()
            || valid_slug(&slug);
        accepted.then_some(Self(slug))
    }
}

impl AsRef<str> for ServiceSlug {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServiceSlug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One target the profile pass reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Dedicated(Source),
    Service(ServiceSlug),
}

impl Target {
    pub fn key(&self) -> &str {
        match self {
            Self::Dedicated(source) => source.key(),
            Self::Service(slug) => slug.as_ref(),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// Ordered, deduplicated targets behind the connected apps or servers `slugs`.
pub(super) fn targets(slugs: &[String]) -> Vec<Target> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for slug in slugs {
        let dedicated = Source::from_slug(slug);

        if !dedicated.is_empty() {
            for &source in dedicated {
                let target = Target::Dedicated(source);

                if seen.insert(target.clone()) {
                    out.push(target);
                }
            }
            continue;
        }

        if let Some(service) = ServiceSlug::new(slug) {
            let target = Target::Service(service);

            if seen.insert(target.clone()) {
                out.push(target);
            }
        }
    }

    out
}

/// Display name of a `read:<key>:<finished_at>` origin key for `ListMemoryReads`.
pub(super) fn source_label(key: &str, servers: &[McpServerRow]) -> Option<String> {
    if let Some(source) = Source::ALL.into_iter().find(|source| source.key() == key) {
        return Some(source.name().to_owned());
    }

    if let Some(app) = catalog_app(key) {
        return Some(app.name.to_owned());
    }

    if key == CLOUDFLARE || key == cloudflare::ASSISTANT {
        return Some("Cloudflare".to_owned());
    }

    if let Some(label) = servers
        .iter()
        .find(|row| row.name == key)
        .and_then(|row| row.custom.as_ref())
        .map(|custom| custom.label.clone())
    {
        return Some(label);
    }

    if is_custom(key) {
        return Some(
            ToolApp::Added {
                slug: key.to_owned(),
                destructive: false,
            }
            .name(),
        );
    }

    valid_slug(key).then(|| toolkit_name(key))
}
