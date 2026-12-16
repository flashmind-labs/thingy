//! `thingy://` links: sign-ins coming back from the browser, as the Tauri
//! app takes them (`settings/apps.rs` `open_link`). The bundle may claim
//! another scheme while both apps are installed, so a link reads the same
//! under either.

use super::{notify, open, refresh};
use crate::link::Link;
use gpui_kit::App;
use thingy_desktop_core::{
    address::AssistantAddress,
    center::CenterTarget,
    error::DesktopError,
    events::CoreEvent,
    settings::apps::{McpLink, mcp_link},
    state::LinkState,
};
use thingy_proto::{CompleteLogin, McpCallback, SecretText, login_token};

/// The scheme the released app claims, which the server's links name.
const SCHEME: &str = "thingy";
/// The scheme this app claims while it is installed beside the released one.
const NEXT_SCHEME: &str = "thingy-next";
/// Where a link to the user's own assistant starts.
const ASSISTANT: &str = "thingy://assistant";

/// What a link asks for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DeepLink {
    /// Finish signing this Mac in with the website's token.
    Login(String),
    /// Use the assistant at this address.
    Assistant(String),
    /// An MCP server's sign-in came back.
    McpFinished(McpCallback),
    /// An MCP server's sign-in was cancelled.
    McpCancelled,
}

impl DeepLink {
    /// The link `url` is, under either scheme; None for any other.
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let url = match url.strip_prefix(NEXT_SCHEME) {
            Some(rest) if rest.starts_with("://") => format!("{SCHEME}{rest}"),
            _ => url.to_owned(),
        };

        if url.starts_with("thingy://login") {
            return login_token(&url).map(Self::Login);
        }

        if url.starts_with(ASSISTANT) {
            return Some(Self::Assistant(url));
        }

        match mcp_link(&url)? {
            McpLink::Cancelled => Some(Self::McpCancelled),
            McpLink::Finish(callback) => Some(Self::McpFinished(callback)),
        }
    }
}

/// Does what `url` asks, then shows how it went.
pub(super) fn open(cx: &mut App, url: &str) {
    let Some(link) = DeepLink::parse(url) else {
        log::info!("ignoring a link the app does not know");
        return;
    };

    match link {
        DeepLink::McpCancelled => open::show(cx, Some(CenterTarget::Apps)),
        DeepLink::McpFinished(callback) => finish_mcp(cx, callback),
        DeepLink::Login(token) => login(cx, token),
        DeepLink::Assistant(address) => assistant(cx, address),
    }
}

fn finish_mcp(cx: &mut App, callback: McpCallback) {
    let finished = Link::global(cx).run(|thingy| async move {
        let failed = thingy.finish_mcp_sign_in(callback).await;
        thingy.events().send(CoreEvent::McpSignedIn(failed.clone()));
        Ok(failed)
    });
    cx.spawn(async move |cx| {
        let failed = finished.await;
        cx.update(|cx| {
            open::show(cx, Some(CenterTarget::Apps));

            match failed {
                Ok(None) => {}
                Ok(Some(why)) => notify::text(cx, "Could not connect the app", &why),
                Err(why) => notify::text(cx, "Could not connect the app", &why.to_string()),
            }
        });
    })
    .detach();
}

fn login(cx: &mut App, token: String) {
    let finished = Link::global(cx).run(|thingy| async move {
        let token = SecretText::new(token.trim());
        let done = thingy.guest_call(CompleteLogin { token }).await;

        if let Err(e) = &done {
            thingy.events().send(CoreEvent::LoginFailed(e.to_string()));
        }

        done?;

        if thingy.link_state() != LinkState::Linked {
            // The key is on the account now; its events stream opens as it.
            thingy.restart_events();
            thingy.set_link_state(LinkState::Linked);
        }

        Ok(())
    });
    cx.spawn(async move |cx| {
        let finished = finished.await;
        cx.update(|cx| {
            refresh(cx);
            open::show(cx, None);

            if let Err(why) = finished {
                notify::text(cx, "Could not sign in", &why.to_string());
            }
        });
    })
    .detach();
}

fn assistant(cx: &mut App, address: String) {
    let connected = Link::global(cx).run(|thingy| async move {
        let connected = async {
            let address = address
                .parse::<AssistantAddress>()
                .map_err(|e| DesktopError::BadRequest(e.to_string()))?;
            thingy.connect_assistant(address).await
        }
        .await;
        let events = thingy.events();

        match &connected {
            Ok(moved) => {
                events.send(CoreEvent::SignedOut(false));
                events.send(CoreEvent::AssistantConnected(*moved));
            }
            Err(e) => events.send(CoreEvent::AssistantFailed(e.to_string())),
        }

        connected.map(|_| ())
    });
    cx.spawn(async move |cx| {
        let connected = connected.await;
        cx.update(|cx| {
            refresh(cx);
            open::show(cx, None);

            if let Err(why) = connected {
                notify::text(cx, "Could not reach your assistant", &why.to_string());
            }
        });
    })
    .detach();
}
