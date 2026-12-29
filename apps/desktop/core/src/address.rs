//! Where this app's assistant answers: the address a person pastes or a
//! `thingy://assistant` link brings, and which of the app's addresses wins.

use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use url::Url;

/// What starts an address: `iroh:<endpoint id>`.
const IROH_PREFIX: &str = "iroh:";
/// The link the website hands back: `thingy://assistant?address=iroh:<endpoint id>`.
const LINK_SCHEME: &str = "thingy";
const LINK_HOST: &str = "assistant";
const LINK_ADDRESS: &str = "address";
/// The code of an invitation, beside the address of the server it is for.
const LINK_CODE: &str = "code";
/// An endpoint id in hex.
const ID_LENGTH: usize = 64;

/// An assistant's address, `iroh:<64 hex>`: the server's endpoint id and
/// nothing else, so a pasted value cannot name where to dial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AssistantAddress(EndpointId);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error(
        "That is not an assistant's address. It starts with iroh: and has 64 letters and numbers after it."
    )]
    NotAnAddress,
}

impl FromStr for AssistantAddress {
    type Err = AddressError;

    /// Takes `iroh:<64 hex>`, the 64 hex alone, or a `thingy://assistant`
    /// link that carries either.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let linked = linked_address(text);
        let text = linked.as_deref().unwrap_or(text).trim();
        let id = text.strip_prefix(IROH_PREFIX).unwrap_or(text);

        if id.len() != ID_LENGTH || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(AddressError::NotAnAddress);
        }

        id.to_ascii_lowercase()
            .parse::<EndpointId>()
            .map(Self)
            .map_err(|_| AddressError::NotAnAddress)
    }
}

/// The link that invites a person to the server `id` with `code`.
pub fn invitation_link(id: EndpointId, code: &str) -> String {
    format!("{LINK_SCHEME}://{LINK_HOST}?{LINK_ADDRESS}={IROH_PREFIX}{id}&{LINK_CODE}={code}")
}

/// The code of the invitation a `thingy://assistant` link carries, if it is one.
pub fn linked_code(text: &str) -> Option<String> {
    linked(text, LINK_CODE)
}

/// The address a `thingy://assistant` link carries, None for any other text.
fn linked_address(text: &str) -> Option<String> {
    linked(text, LINK_ADDRESS)
}

/// What a `thingy://assistant` link carries under `key`.
fn linked(text: &str, key: &str) -> Option<String> {
    let url = Url::parse(text).ok()?;

    if url.scheme() != LINK_SCHEME || url.host_str() != Some(LINK_HOST) {
        return None;
    }

    url.query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

impl TryFrom<String> for AssistantAddress {
    type Error = AddressError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl fmt::Display for AssistantAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{IROH_PREFIX}{}", self.0)
    }
}

impl From<AssistantAddress> for String {
    fn from(address: AssistantAddress) -> Self {
        address.to_string()
    }
}

/// Where the address in use came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddressSource {
    /// `THINGY_SERVER_URL` as the app was started. Fixed until it quits.
    Started,
    /// Saved by the connect screen or a `thingy://assistant` link.
    Saved,
    /// `THINGY_SERVER_URL` as the app was built.
    Built,
    /// The server on this computer, in a build made for development.
    Local,
}

/// The address the app talks to: a URL or `iroh:<endpoint id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerChoice {
    pub address: String,
    pub source: AddressSource,
}

/// The addresses the app may have, each None when it has no such one.
#[derive(Debug, Default)]
pub struct Candidates<'a> {
    pub started_with: Option<String>,
    pub saved: Option<&'a AssistantAddress>,
    pub built_with: Option<&'a str>,
    pub local: Option<&'a str>,
}

/// The address started with, unless it is empty, then the saved one, the one
/// built in and the local one. None when there is none: the app asks for one.
pub fn chosen_server(candidates: Candidates<'_>) -> Option<ServerChoice> {
    let choice = |address: String, source| ServerChoice { address, source };
    let filled = |address: &&str| !address.trim().is_empty();

    candidates
        .started_with
        .filter(|address| !address.trim().is_empty())
        .map(|address| choice(address, AddressSource::Started))
        .or_else(|| {
            candidates
                .saved
                .map(|address| choice(address.to_string(), AddressSource::Saved))
        })
        .or_else(|| {
            candidates
                .built_with
                .filter(filled)
                .map(|address| choice(address.to_owned(), AddressSource::Built))
        })
        .or_else(|| {
            candidates
                .local
                .map(|address| choice(address.to_owned(), AddressSource::Local))
        })
}
