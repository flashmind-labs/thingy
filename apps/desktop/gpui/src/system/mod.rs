//! The app's place in macOS outside its windows: the menu bar icon and its
//! menu, the Dock, `thingy://` links, notifications, the login item, a
//! single copy running, and updates.
//!
//! The main window is the shell's: this module opens it through the
//! closure `init` takes and sends it actions by name, so it needs none of
//! the shell's types.

mod dock;
mod links;
mod login_item;
#[cfg(any(target_os = "macos", test))]
mod menu;
mod notify;
mod open;
#[cfg(target_os = "macos")]
mod single;
#[cfg(target_os = "macos")]
mod tray;
#[cfg(target_os = "macos")]
mod updates;

pub use open::OpenMain;

use futures::{StreamExt, channel::mpsc};
use gpui_kit::{App, Application};

/// Passed to the app when it starts as a login item, so it stays in the menu
/// bar.
pub const LOGIN_ARG: &str = "--login";

/// How the app was started, and the links macOS hands it.
pub struct Launch {
    login_item: bool,
    links: mpsc::UnboundedReceiver<Vec<String>>,
}

/// Before the app runs: hands over to a copy already running, starts
/// without a Dock icon, and listens for links and clicks on the app's icon.
pub fn prepare(app: Application) -> (Application, Launch) {
    #[cfg(target_os = "macos")]
    single::hand_over();

    // Accessory before launching, so the Dock never shows the icon of a
    // login item; opening the window joins the Dock.
    #[cfg(target_os = "macos")]
    let app = app.with_windowing(gpui_kit::WindowingRequest::Headless);

    let (sender, links) = mpsc::unbounded();
    app.on_open_urls(move |urls| {
        if sender.unbounded_send(urls).is_err() {
            log::warn!("a link came after the app stopped listening");
        }
    });
    // Opening the app again, from Finder or the Dock, shows its window.
    app.on_reopen(|cx| open::show(cx, None));
    let login_item = std::env::args().any(|arg| arg == LOGIN_ARG);

    (app, Launch { login_item, links })
}

/// Once the app runs: the menu bar icon, notifications, updates and links,
/// then the main window unless the app started as a login item.
pub fn init(cx: &mut App, launch: Launch, open_main: OpenMain) {
    let Launch { login_item, links } = launch;

    open::init(cx, open_main);
    dock::init(cx);
    notify::init(cx);
    #[cfg(target_os = "macos")]
    {
        if let Err(e) = tray::install(cx) {
            log::warn!("putting the icon in the menu bar: {e:#}");
        }

        updates::start(cx);
    }
    cx.background_executor()
        .spawn(async { login_item::refresh() })
        .detach();
    follow_links(cx, links);

    if !login_item {
        open::show(cx, None);
    }
}

/// Opens each link macOS hands the app, while it runs or as the reason it
/// started.
fn follow_links(cx: &mut App, mut links: mpsc::UnboundedReceiver<Vec<String>>) {
    cx.spawn(async move |cx| {
        while let Some(urls) = links.next().await {
            cx.update(|cx| {
                for url in urls {
                    links::open(cx, &url);
                }
            });
        }
    })
    .detach();
}

/// The tray menu again, after the link to the server or the chats changed.
pub fn refresh(cx: &mut App) {
    #[cfg(target_os = "macos")]
    tray::refresh(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

#[cfg(test)]
#[path = "../tests/system.rs"]
mod tests;
