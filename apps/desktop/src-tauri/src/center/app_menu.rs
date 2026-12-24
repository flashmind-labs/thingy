//! The app's menu bar: the default menus, with Report a Problem in Help.
//! The tray's menu handler hears every menu's events, so it opens the sheet
//! for this item too.

#[cfg(not(any(target_os = "windows", target_os = "android", target_os = "ios")))]
use crate::tray::REPORT;
use tauri::App;
#[cfg(not(any(target_os = "windows", target_os = "android", target_os = "ios")))]
use tauri::menu::{HELP_SUBMENU_ID, Menu, MenuItem, Submenu};

#[cfg(not(any(target_os = "windows", target_os = "android", target_os = "ios")))]
pub(crate) fn install(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let menu = Menu::default(handle)?;
    let report = MenuItem::with_id(handle, REPORT, "Report a Problem…", true, None::<&str>)?;
    let help = menu.get(HELP_SUBMENU_ID);

    match help.as_ref().and_then(|item| item.as_submenu()) {
        Some(help) => help.append(&report)?,
        None => menu.append(&Submenu::with_items(handle, "Help", true, &[&report])?)?,
    }

    handle.set_menu(menu)?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub(crate) fn install(app: &App) -> tauri::Result<()> {
    app.remove_menu()?;
    Ok(())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn install(_app: &App) -> tauri::Result<()> {
    Ok(())
}
