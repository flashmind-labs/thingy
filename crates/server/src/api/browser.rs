//! The server's browser, shown live in the app.

use super::Reply;
use crate::{
    api::router::{Cx, Sink, Uplink},
    browser,
    protocol::{BrowserEvent, BrowserInput, WatchBrowser},
};

pub(super) async fn watch_browser(
    cx: Cx,
    req: WatchBrowser,
    uplink: Uplink<BrowserInput>,
    sink: Sink<BrowserEvent>,
) -> Reply<()> {
    // A chat not started yet has no id, and no page.
    let chat = req.session_id.map(|id| id.to_string()).unwrap_or_default();

    match cx.app.browsers.of(cx.user.id(), &chat) {
        Some(browser) => browser::watch(browser, uplink, sink).await,
        None => Ok(sink.send(&BrowserEvent::Unavailable {}).await?),
    }
}
