//! The tray icon and its menu: Recent chats and the app's own items, and
//! what a click on one opens.

use crate::{
    bar,
    center::{self, CenterTarget},
    platform::update,
    thingy::{SERVER_ENABLED, Thingy, state::LinkState},
};
use std::{
    cmp::Reverse,
    sync::{Arc, Mutex, PoisonError},
};
use tauri::{
    App, AppHandle, Emitter, Manager, Wry,
    image::Image,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
};
use thingy_proto::Session;

const TRAY: &str = "thingy";
/// Chats listed under Recent in the tray menu.
const RECENT: usize = 5;
/// Menu ids of Recent's items start with this, then the session id.
const CHAT_ITEM: &str = "chat:";
/// Report a Problem, in the tray menu and the app's Help menu.
pub(crate) const REPORT: &str = "report-problem";

/// The latest chats, kept so the tray menu can be built without waiting on
/// the server.
#[derive(Default)]
pub(crate) struct Recent(Mutex<Vec<Session>>);

/// Puts the icon in the menu bar and fetches Recent for its menu.
pub(crate) fn install(app: &App, thingy: &Thingy) -> tauri::Result<()> {
    let handle = app.handle();
    let icon = Image::from_bytes(include_bytes!("../../icons/tray.png"))?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Thingy")
        .menu(&menu(handle, thingy)?)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu)
        .build(app)?;
    tauri::async_runtime::spawn(refresh_recent(handle.clone()));
    Ok(())
}

fn menu(app: &AppHandle, thingy: &Thingy) -> tauri::Result<Menu<Wry>> {
    let link = thingy.link_state();
    let linked = link == LinkState::Linked;
    let status = match link {
        LinkState::Linked => "Linked to your phone",
        LinkState::Unlinked if thingy.signed_out() => "Signed out of the Thingy server",
        LinkState::Unlinked => "No subscription",
        LinkState::Revoked => "Removed from the account",
    };
    let menu = Menu::new(app)?;
    let item = |id: &str, title: &str, enabled: bool, keys: Option<&str>| {
        menu.append(&MenuItem::with_id(app, id, title, enabled, keys)?)
    };
    let separator = || menu.append(&PredefinedMenuItem::separator(app)?);
    item("open-center", "Open Thingy", true, Some("CmdOrCtrl+o"))?;
    item("open-bar", "Quick chat", true, None)?;
    // A menu shortcut cannot show a double tap, so it gets a line of its own.
    let shortcut = if cfg!(target_os = "windows") {
        "Or press Ctrl+Alt+Space, anywhere"
    } else {
        "Or press Option twice, anywhere"
    };
    item("hotkey", shortcut, false, None)?;
    separator()?;
    // The server's state, only where there is a server.
    if SERVER_ENABLED {
        item("status", status, false, None)?;
        separator()?;
    }
    // Without a subscription the assistant's items are not there at all.
    if linked {
        item("new", "New chat", true, Some("CmdOrCtrl+n"))?;
        let chats = app
            .state::<Recent>()
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let recent = Submenu::with_id(app, "recent", "Recent", !chats.is_empty())?;

        for chat in &chats {
            let title = if chat.title.is_empty() {
                "New chat"
            } else {
                chat.title.as_str()
            };
            let id = format!("{CHAT_ITEM}{}", chat.id);
            recent.append(&MenuItem::with_id(app, id, title, true, None::<&str>)?)?;
        }

        menu.append(&recent)?;
        for (id, title, keys) in [
            ("memories", "Memories", "CmdOrCtrl+m"),
            ("routines", "Routines", "CmdOrCtrl+j"),
            ("skills", "Skills", "CmdOrCtrl+l"),
        ] {
            item(id, title, true, Some(keys))?;
        }
        item("apps", "Apps", true, None)?;
        separator()?;
    }

    if SERVER_ENABLED && !linked {
        let title = if thingy.signed_out() {
            "Sign in"
        } else {
            "Subscription"
        };
        item("link", title, true, None)?;
    }

    item(REPORT, "Report a Problem", true, None)?;
    item("settings", "Settings", true, Some("CmdOrCtrl+,"))?;

    match update::ready(app) {
        Some(_) => item("restart-update", "Restart to Update Thingy", true, None)?,
        None => item("check-update", "Check for Updates", true, None)?,
    }

    item("show-logs", "Show Logs", true, None)?;
    separator()?;
    item("quit", "Quit Thingy", true, Some("CmdOrCtrl+q"))?;
    Ok(menu)
}

pub(crate) fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return;
    };
    let thingy = app.state::<Arc<Thingy>>();

    match menu(app, &thingy) {
        Ok(menu) => {
            let _ = tray.set_menu(Some(menu));
        }
        Err(e) => log::warn!("building the tray menu: {e}"),
    }
}

/// Tells the bar and the tray this Mac now signs into an account.
pub(crate) fn became_linked(app: &AppHandle) {
    let _ = app.emit("link-state", LinkState::Linked);
    refresh(app);
    tauri::async_runtime::spawn(refresh_recent(app.clone()));
}

/// Fetches the latest chats for Recent and rebuilds the menu.
pub(crate) async fn refresh_recent(app: AppHandle) {
    let thingy = app.state::<Arc<Thingy>>().inner().clone();

    if thingy.link_state() != LinkState::Linked {
        return;
    }

    match thingy.sessions().await {
        Ok(mut chats) => {
            // The server lists pinned chats first; Recent is by time.
            chats.sort_by_key(|c| Reverse(c.updated_at));
            chats.truncate(RECENT);
            *app.state::<Recent>()
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = chats;
            refresh(&app);
        }
        Err(e) => log::warn!("listing chats for the tray: {e}"),
    }
}

/// The window view a tray item opens once linked, if it opens one.
fn tray_target(id: &str) -> Option<CenterTarget> {
    match id {
        "apps" => Some(CenterTarget::Apps),
        "memories" => Some(CenterTarget::Memories),
        "routines" => Some(CenterTarget::Routines),
        "skills" => Some(CenterTarget::Skills),
        "settings" | "link" => Some(CenterTarget::Settings),
        REPORT => Some(CenterTarget::Report),
        _ => None,
    }
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    if let Some(id) = event.id().as_ref().strip_prefix(CHAT_ITEM) {
        app.state::<Arc<Thingy>>().set_session(Some(id.to_owned()));
        bar::show(app, Some("open"));
        return;
    }
    // Without a subscription only Settings, where it is signed in, and
    // Report a Problem open. This handler hears every menu's events, so the
    // Help menu's Report a Problem opens here too.
    if let Some(target) = tray_target(event.id().as_ref())
        && (app.state::<Arc<Thingy>>().link_state() == LinkState::Linked
            || matches!(target, CenterTarget::Settings | CenterTarget::Report))
    {
        let pending = app.state::<center::Pending>();

        if let Err(e) = center::open_on(app, &pending, target) {
            log::warn!("opening the command center: {e}");
        }

        return;
    }

    match event.id().as_ref() {
        "open-bar" => bar::show(app, Some("tray")),
        "open-center" => {
            if let Err(e) = center::open(app) {
                log::warn!("opening the command center: {e}");
            }
        }
        "new" => {
            app.state::<Arc<Thingy>>().set_session(None);
            bar::show(app, Some("new"));
        }
        // Without a subscription these stay in the bar, which says so.
        view @ ("apps" | "memories" | "routines" | "skills") => bar::show(app, Some(view)),
        "check-update" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { update::check(&app, true).await });
        }
        "restart-update" => update::restart(app),
        "show-logs" => {
            if let Err(e) = crate::bar::app::open_log() {
                log::warn!("showing the logs: {e}");
            }
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

#[cfg(test)]
#[path = "../tests/tray_menu.rs"]
mod tests;
