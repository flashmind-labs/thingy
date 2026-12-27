//! Publishes the server on the owner's Cloudflare domain, over Cloudflare's own
//! MCP server, where Thingy registers itself: the sign-in, the
//! calls that make a tunnel and its DNS record, undoing them, and the process.

mod api;
pub(crate) mod process;
mod sign_in;

pub(crate) use api::{Api, Plan, Published, Site, Zone};
pub(crate) use process::{Install, Runner};
pub(crate) use sign_in::{CALLBACK_PATH, authorize_url, exchange, register};

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Where Cloudflare answers; tests put a server of their own here.
#[derive(Clone, Debug)]
pub(crate) struct Endpoints {
    pub(crate) register: String,
    pub(crate) authorize: String,
    pub(crate) token: String,
    pub(crate) mcp: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            register: "https://mcp.cloudflare.com/register".to_owned(),
            authorize: "https://mcp.cloudflare.com/authorize".to_owned(),
            token: "https://mcp.cloudflare.com/token".to_owned(),
            mcp: "https://mcp.cloudflare.com/mcp".to_owned(),
        }
    }
}

/// Why publishing could not go on, worded for the user.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CloudflareError {
    #[error("Cloudflare did not answer. Try again in a moment.")]
    Unreachable(#[source] reqwest::Error),
    #[error("Cloudflare refused: {0}")]
    Refused(String),
    #[error("Cloudflare sent an answer Thingy does not understand.")]
    Unreadable,
    #[error("The Cloudflare sign-in ran out. Sign in again.")]
    SignedOut,
    #[error(
        "Cloudflare gave Thingy too little access. Sign in again and pick \"Requested scopes\"."
    )]
    Access,
    #[error("Cloudflare no longer has it.")]
    NotFound,
    #[error("Use letters, numbers and hyphens for the name, such as thingy.")]
    Name,
    /// The cleanup after a failure failed too.
    #[error("{cause} These are still on Cloudflare, remove them there: {left}.")]
    Leftover {
        cause: Box<CloudflareError>,
        left: String,
    },
}

/// The local address `cloudflared` sends requests to, when the server listens on `listen`.
pub(crate) fn origin(listen: SocketAddr) -> String {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, listen.port()))
}

/// `name` on `zone`; an empty name is the zone itself. One label only, since
/// Cloudflare's free certificates do not cover a deeper one.
pub(crate) fn hostname(name: &str, zone: &str) -> Result<String, CloudflareError> {
    let name = name.trim().to_ascii_lowercase();

    if name.is_empty() {
        return Ok(zone.to_owned());
    }

    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    let valid = name.len() <= 63
        && name.bytes().all(plain)
        && !name.starts_with('-')
        && !name.ends_with('-');
    valid
        .then(|| format!("{name}.{zone}"))
        .ok_or(CloudflareError::Name)
}

#[cfg(test)]
#[path = "../../tests/apps_cloudflare_api.rs"]
pub(crate) mod tests;
