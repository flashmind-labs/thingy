//! The window's keys and the app's menu bar: `ui/windowkeys.ts`, the zoom
//! keys of `ui/zoom.ts`, ⌘B from `center/notices.ts`, and the menus Tauri's
//! default menu has (`center/app_menu.rs`), as gpui actions.

use gpui_kit::{
    App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, actions,
    base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
};
use thingy_desktop_core::state::Zoom;

actions!(
    thingy,
    [
        /// ⌘[: the page before.
        Back,
        /// ⌘]: the page after.
        Forward,
        /// ⌘W: the window hides instead of closing, and keeps its page.
        CloseWindow,
        /// ⌘K: search chats and pages.
        OpenPalette,
        /// ⌘,: Settings, over the page.
        OpenSettings,
        /// ⌘/: the keyboard shortcuts, open or shut.
        ToggleShortcuts,
        /// ⌘B: the notices, open or shut.
        ToggleNotices,
        /// ⌘M
        ShowMemories,
        /// ⌘J
        ShowRoutines,
        /// ⌘L
        ShowSkills,
        /// Folds the sidebar to its icons, or opens it again.
        ToggleSidebar,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Minimize,
        ZoomWindow,
        ToggleFullScreen,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        ReportProblem,
        /// Esc: closes what is open over the page.
        Dismiss,
    ]
);

/// The key context the main window's root sets, so its keys stay out of
/// other windows.
pub const CONTEXT: &str = "Thingy";

/// `key` with ⌘ on macOS and Ctrl elsewhere, as `commandKey` has it.
macro_rules! cmd {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// Binds the window's keys.
pub fn bind(cx: &mut App) {
    cx.bind_keys(bindings());
}

/// The window's keys, and the app's.
pub fn bindings() -> Vec<KeyBinding> {
    let window = Some(CONTEXT);

    vec![
        KeyBinding::new(cmd!("["), Back, window),
        KeyBinding::new(cmd!("]"), Forward, window),
        KeyBinding::new(cmd!("w"), CloseWindow, window),
        KeyBinding::new(cmd!("k"), OpenPalette, window),
        KeyBinding::new(cmd!(","), OpenSettings, window),
        KeyBinding::new(cmd!("/"), ToggleShortcuts, window),
        KeyBinding::new(cmd!("b"), ToggleNotices, window),
        KeyBinding::new(cmd!("m"), ShowMemories, window),
        KeyBinding::new(cmd!("j"), ShowRoutines, window),
        KeyBinding::new(cmd!("l"), ShowSkills, window),
        KeyBinding::new("escape", Dismiss, window),
        KeyBinding::new(cmd!("="), ZoomIn, None),
        KeyBinding::new(cmd!("+"), ZoomIn, None),
        KeyBinding::new(cmd!("shift-="), ZoomIn, None),
        KeyBinding::new(cmd!("-"), ZoomOut, None),
        KeyBinding::new(cmd!("0"), ZoomReset, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new(cmd!("q"), Quit, None),
    ]
}

/// The menu bar: Tauri's default menus, with Back, Forward and the zoom in
/// View, and Report a Problem in Help. Minimize has no key, since ⌘M opens
/// Memories.
pub fn menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Thingy").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Thingy", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Thingy", Quit),
        ]),
        Menu::new("File").items([MenuItem::action("Close Window", CloseWindow)]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Back", Back),
            MenuItem::action("Forward", Forward),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action("Actual Size", ZoomReset),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Enter Full Screen", ToggleFullScreen),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", ZoomWindow),
        ]),
        Menu::new("Help").items([MenuItem::action("Report a Problem…", ReportProblem)]),
    ]);
}

/// What a zoom key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

/// The step of each zoom key, in percent.
const ZOOM_STEP: u16 = 10;

/// The zoom after `step`: one step from the nearest step, kept between 70%
/// and 200% (`nextZoom`).
pub fn next_zoom(at: Zoom, step: ZoomStep) -> Zoom {
    let nearest = (at.percent() + ZOOM_STEP / 2) / ZOOM_STEP * ZOOM_STEP;

    match step {
        ZoomStep::Reset => Zoom::default(),
        ZoomStep::In => Zoom::new(nearest + ZOOM_STEP),
        ZoomStep::Out => Zoom::new(nearest.saturating_sub(ZOOM_STEP)),
    }
}
