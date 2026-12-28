//! The server's browser, shown live in the app.

use super::Reply;
use crate::{
    api::router::{Cx, Sink, Uplink},
    browser,
    protocol::{
        ApiError, BrowserEvent, BrowserField, BrowserInput, GetBrowserField, UseBrowserPage,
        WatchBrowser,
    },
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
        Some(browser) => {
            let shows = browser::Shows {
                stuck: req.stuck,
                dialogs: req.dialogs,
            };
            browser::watch(browser, shows, uplink, sink).await
        }
        None => Ok(sink.send(&BrowserEvent::Unavailable {}).await?),
    }
}

pub(super) async fn get_browser_field(cx: Cx, req: GetBrowserField) -> Reply<BrowserField> {
    Ok(
        match cx
            .app
            .browsers
            .of(cx.user.id(), &req.session_id.to_string())
        {
            Some(browser) => browser.field().await,
            None => BrowserField::None {},
        },
    )
}

pub(super) async fn use_browser_page(cx: Cx, req: UseBrowserPage) -> Reply<()> {
    let chat = req.session_id.to_string();

    match cx.app.browsers.of(cx.user.id(), &chat) {
        Some(browser) => browser
            .use_page(req.act)
            .await
            .map_err(ApiError::bad_request),
        None => Ok(()),
    }
}
