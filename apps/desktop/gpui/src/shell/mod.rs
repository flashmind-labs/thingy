//! The main window's shell: its routes and history, the sidebar, the
//! title bar, the keys and menus, and where the window was.

mod frame;
mod keys;
mod pane;
mod route;
mod router;
mod sidebar;
mod window;

pub use frame::{MIN_SIZE, opening};
pub use window::Center;

use crate::{prefs::Prefs, theme::Tokens, ui};
use gpui_kit::App;
use keys::{Hide, HideOthers, Quit, ShowAll, ZoomIn, ZoomOut, ZoomReset, ZoomStep, next_zoom};

/// Binds the keys, sets the menu bar and handles the actions that belong
/// to the app rather than a window.
pub fn init(cx: &mut App) {
    keys::bind(cx);
    keys::menus(cx);
    cx.on_action(|_: &ZoomIn, cx| zoom(ZoomStep::In, cx));
    cx.on_action(|_: &ZoomOut, cx| zoom(ZoomStep::Out, cx));
    cx.on_action(|_: &ZoomReset, cx| zoom(ZoomStep::Reset, cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Quit, cx| cx.quit());
}

/// Draws every window at the saved zoom.
pub fn apply_zoom(cx: &mut App) {
    ui::set_zoom(Prefs::global(cx).saved().zoom.percent());
}

/// ⌘= ⌘- ⌘0: one level for the app, saved, and every window drawn at it.
fn zoom(step: ZoomStep, cx: &mut App) {
    let zoom = next_zoom(Prefs::global(cx).saved().zoom, step);

    Prefs::update(cx, |saved| saved.zoom = zoom);
    apply_zoom(cx);
    // The skin's corners and label size are in zoomed pixels too.
    Tokens::switch(Tokens::global(cx).skin, cx);
}

#[cfg(test)]
#[path = "../tests/shell.rs"]
mod tests;
