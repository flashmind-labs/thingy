//! The icon in the menu bar and its menu, drawn by AppKit through
//! `tray-icon`. Its clicks come back on the foreground, where `menu`
//! decides what they do.

use super::{
    menu::{self, Command, Entry, Pick, TrayState},
    open, updates,
};
use crate::link::Link;
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{App, Global};
use std::time::{Duration, Instant};
use thingy_desktop_core::{events::CoreEvent, platform::logfile, state::LinkState};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{
        IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
        accelerator::Accelerator,
    },
};

/// Hovering the icon fetches Recent again at most this often, so the menu
/// is fresh by the time it opens.
const HOVER_REFRESH: Duration = Duration::from_secs(30);

struct Tray {
    icon: TrayIcon,
    state: TrayState,
    refreshed: Option<Instant>,
}

impl Global for Tray {}

/// Puts the icon in the menu bar, follows its clicks and fetches Recent.
pub(super) fn install(cx: &mut App) -> anyhow::Result<()> {
    let state = TrayState::default();
    let icon = TrayIconBuilder::new()
        .with_icon(icon()?)
        .with_icon_as_template(true)
        .with_tooltip("Thingy")
        .with_menu(Box::new(build(&state)?))
        .with_menu_on_left_click(true)
        .build()?;
    cx.set_global(Tray {
        icon,
        state,
        refreshed: None,
    });

    follow_clicks(cx);
    follow_events(cx);
    refresh(cx);
    Ok(())
}

/// Fetches the link's state and Recent, then builds the menu again.
pub(super) fn refresh(cx: &mut App) {
    if !cx.has_global::<Tray>() {
        return;
    }

    cx.global_mut::<Tray>().refreshed = Some(Instant::now());

    let fetched = Link::global(cx).run(|thingy| async move {
        let link = thingy.link_state();
        let recent = match link {
            LinkState::Linked => match thingy.sessions().await {
                Ok(chats) => menu::recent(chats),
                Err(e) => {
                    log::warn!("listing chats for the tray: {e}");
                    Vec::new()
                }
            },
            _ => Vec::new(),
        };

        Ok(TrayState {
            link,
            signed_out: thingy.signed_out(),
            recent,
        })
    });
    cx.spawn(async move |cx| {
        // No key or no server reads as not linked.
        let state = fetched.await.unwrap_or_default();
        cx.update(|cx| show(cx, state));
    })
    .detach();
}

fn show(cx: &mut App, state: TrayState) {
    let tray = cx.global_mut::<Tray>();
    log::debug!("menu bar icon at {:?}", tray.icon.rect());

    if tray.state == state {
        return;
    }

    match build(&state) {
        Ok(menu) => tray.icon.set_menu(Some(Box::new(menu))),
        Err(e) => log::warn!("building the tray menu: {e}"),
    }

    tray.state = state;
}

/// The icon, a template image so AppKit tints it for the menu bar.
fn icon() -> anyhow::Result<Icon> {
    let image = image::load_from_memory(include_bytes!("../../assets/tray.png"))?.into_rgba8();
    let (width, height) = image.dimensions();
    Ok(Icon::from_rgba(image.into_raw(), width, height)?)
}

fn build(state: &TrayState) -> tray_icon::menu::Result<Menu> {
    let menu = Menu::new();

    for entry in state.entries() {
        match entry {
            Entry::Item {
                item,
                title,
                enabled,
                keys,
            } => {
                let keys = keys.and_then(|keys| keys.parse::<Accelerator>().ok());
                menu.append(&MenuItem::with_id(item.as_ref(), title, enabled, keys))?;
            }
            Entry::Recent(chats) => {
                let recent = Submenu::with_id("recent", "Recent", !chats.is_empty());

                for chat in &chats {
                    let item = MenuItem::with_id(menu::chat_id(chat), &chat.title, true, None);
                    recent.append(&item as &dyn IsMenuItem)?;
                }

                menu.append(&recent)?;
            }
            Entry::Separator => menu.append(&PredefinedMenuItem::separator())?,
        }
    }

    Ok(menu)
}

/// Menu clicks and hovers over the icon, sent from AppKit's handlers to a
/// foreground task.
fn follow_clicks(cx: &mut App) {
    let (picked, mut picks) = mpsc::unbounded::<String>();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = picked.unbounded_send(event.id.0);
    }));
    let (hovered, mut hovers) = mpsc::unbounded::<()>();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(event, TrayIconEvent::Enter { .. }) {
            let _ = hovered.unbounded_send(());
        }
    }));

    cx.spawn(async move |cx| {
        while let Some(id) = picks.next().await {
            cx.update(|cx| pick(cx, &id));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while hovers.next().await.is_some() {
            cx.update(|cx| {
                let stale = cx
                    .global::<Tray>()
                    .refreshed
                    .is_none_or(|at| at.elapsed() >= HOVER_REFRESH);

                if stale {
                    refresh(cx);
                }
            });
        }
    })
    .detach();
}

/// Builds the menu again when the chats or the link change.
fn follow_events(cx: &mut App) {
    let subscribed = Link::global(cx).run(|thingy| async move { Ok(thingy.events().subscribe()) });
    cx.spawn(async move |cx| {
        let Ok(mut events) = subscribed.await else {
            return;
        };

        loop {
            match events.recv().await {
                Ok(
                    CoreEvent::SessionsChanged(_)
                    | CoreEvent::AssistantConnected(_)
                    | CoreEvent::SignedOut(_),
                ) => cx.update(refresh),
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => cx.update(refresh),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
    .detach();
}

fn pick(cx: &mut App, id: &str) {
    let Some(pick) = Pick::parse(id) else {
        return;
    };

    match menu::command(&pick, &cx.global::<Tray>().state) {
        Command::Open(target) => open::show(cx, target),
        Command::CheckUpdate => updates::check(cx),
        Command::ShowLogs => match logfile::dir() {
            Some(dir) => cx.open_with_system(&dir),
            None => log::warn!("no home folder for the logs"),
        },
        Command::Quit => cx.quit(),
        Command::Nothing => {}
    }
}
