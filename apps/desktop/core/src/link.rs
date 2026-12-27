//! Reaching the server: which address the app uses and the client for it.

use crate::{
    address::{AssistantAddress, Candidates, ServerChoice, chosen_server},
    identity::{Identity, secret_key},
};
use std::env;
use thingy_proto::{ApiError, ListChats, ListSessions, Platform, Session, client::Client};

/// The variable that names the server: a URL, or `iroh:<endpoint id>` for
/// one reached by its iroh endpoint (see `ServerAddress`).
pub const SERVER_VARIABLE: &str = "THINGY_SERVER_URL";
/// The server a development build reaches when it has no other address.
pub const LOCAL_SERVER: &str = "http://127.0.0.1:47122";
/// What an old server answers a request it does not know.
const UNKNOWN_OP: &str = "unknown op";

/// Where the server answers: `THINGY_SERVER_URL` as the app was started with
/// it, so a built app is pointed at a server without building it again, else
/// the address the user saved, else the one built in, else `local`. None when
/// the app has none and must ask.
pub fn server_choice(
    saved: Option<&AssistantAddress>,
    local: Option<&str>,
) -> Option<ServerChoice> {
    chosen_server(Candidates {
        started_with: env::var(SERVER_VARIABLE).ok(),
        saved,
        built_with: option_env!("THINGY_SERVER_URL"),
        local,
    })
}

/// Whether this app has a panel for the server's browser; the phone's has no room for it.
pub(crate) const SHOWS_BROWSER: bool = cfg!(not(any(target_os = "android", target_os = "ios")));

/// The platform this build runs on.
pub fn current_platform() -> Platform {
    #[cfg(target_os = "android")]
    {
        Platform::Android {}
    }
    #[cfg(target_os = "ios")]
    {
        Platform::Ios {}
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Platform::Macos {}
    }
}

/// A client for the server at `address` that signs with this device's key
/// and names the app at `version`.
pub fn client_at(address: &str, identity: &Identity, version: &str) -> anyhow::Result<Client> {
    Ok(Client::new(address, secret_key(identity))?.with_app(current_platform(), version))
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
