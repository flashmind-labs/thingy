//! The server's browser, shown live in the app.

use super::Reply;
use crate::{
    api::router::{Cx, Sink, Uplink},
    browser,
    protocol::{BrowserEvent, BrowserInput, WatchBrowser},
};

pub(super) async fn watch_browser(
    cx: Cx,
    _: WatchBrowser,
    uplink: Uplink<BrowserInput>,
    sink: Sink<BrowserEvent>,
) -> Reply<()> {
    match cx.app.browsers.of(cx.user.id()) {
        Some(browser) => browser::watch(browser, uplink, sink).await,
        None => Ok(sink.send(&BrowserEvent::Unavailable {}).await?),
    }
}
