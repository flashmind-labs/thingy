//! Reaching the server: which address the app uses and the client for it.

use crate::{
    address::{AssistantAddress, Candidates, ServerChoice, chosen_server},
    error::{DesktopError, Result},
    identity::{Identity, secret_key},
};
use std::env;
use thingy_proto::{ApiError, ListChats, ListSessions, Platform, Session, client::Client};
use url::Url;

/// The variable that names the server: a URL, or `iroh:<endpoint id>` for
/// one reached by its iroh endpoint (see `ServerAddress`).
pub const SERVER_VARIABLE: &str = "THINGY_SERVER_URL";
/// The server a development build reaches when it has no other address.
pub const LOCAL_SERVER: &str = "http://127.0.0.1:47122";
/// What an old server answers a request it does not know.
const UNKNOWN_OP: &str = "unknown op";
/// The website that makes a person's assistant and shows its address.
pub const SITE_URL: &str = "https://thingy.flashmind.com";
/// Names another website, for testing.
pub const SITE_VARIABLE: &str = "THINGY_SITE_URL";

/// Where the server answers: `THINGY_SERVER_URL` as the app was started with
/// it, so a built app is pointed at a server without building it again, else
/// the server on this Mac when the app runs one, else the address the user
/// saved, else the one built in, else `local`. None when the app has none and
/// must ask.
pub fn server_choice(
    this_mac: Option<&str>,
    saved: Option<&AssistantAddress>,
    local: Option<&str>,
) -> Option<ServerChoice> {
    chosen_server(Candidates {
        started_with: env::var(SERVER_VARIABLE).ok(),
        this_mac,
        saved,
        built_with: option_env!("THINGY_SERVER_URL"),
        local,
    })
}

/// A client for the server at `address` that signs with this computer's key
/// and names the app as a Mac app at `version`.
pub fn client_at(address: &str, identity: &Identity, version: &str) -> anyhow::Result<Client> {
    Ok(Client::new(address, secret_key(identity))?.with_app(Platform::Macos {}, version))
}

/// The server's chats, newest first as it lists them; the sessions alone
/// from a server too old to list chats.
pub async fn list_chats(client: &Client) -> anyhow::Result<Vec<Session>> {
    match client.call(&ListChats {}).await {
        Ok(chats) => Ok(chats),
        Err(e) if unknown_op(&e) => client.call(&ListSessions {}).await,
        Err(e) => Err(e),
    }
}

/// Whether the server did not know the request.
fn unknown_op(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<ApiError>(), Some(ApiError::BadRequest { message }) if message.starts_with(UNKNOWN_OP))
}

/// The website where the person creates an assistant and gets its address:
/// `THINGY_SITE_URL` when it is set, else the real one.
pub fn assistant_site() -> Result<Url> {
    let site = env::var(SITE_VARIABLE).ok();
    site_url(site.as_deref())
}

/// `site`, unless it is empty, else `SITE_URL`, checked to be a URL.
pub fn site_url(site: Option<&str>) -> Result<Url> {
    let site = site.map(str::trim).filter(|site| !site.is_empty());

    Url::parse(site.unwrap_or(SITE_URL))
        .map_err(|e| DesktopError::BadRequest(format!("{SITE_VARIABLE} is not a URL: {e}")))
}

#[cfg(test)]
#[path = "tests/link.rs"]
mod tests;
