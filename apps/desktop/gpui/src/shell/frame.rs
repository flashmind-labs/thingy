//! Where the main window opens and where it was: the frame saved after a
//! move or resize, and whether it still lies on a screen
//! (`center/window.rs`).

use gpui_kit::{App, Bounds, Pixels, Size, WindowBounds, point, px, size};
use thingy_desktop_core::state::WindowFrame;

/// The window never shrinks below this.
pub const MIN_SIZE: (f32, f32) = (720., 520.);
/// The size the window opens at, on a screen with room for it.
const OPEN_SIZE: (f32, f32) = (1200., 800.);
/// Most of the screen the window opens at, on a small one.
const SHARE: f32 = 0.9;
/// How much of a saved frame must lie on one screen for the window to open
/// there again: enough to see and drag it.
const VISIBLE: (f64, f64) = (80., 40.);

/// A screen's area, in the same logical pixels as a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// The saved frame to open the window at: none when there is none, or it
/// is smaller than the window may be, or not enough of it lies on any of
/// `screens` to see and drag it.
pub fn restore(saved: Option<WindowFrame>, screens: &[Area]) -> Option<WindowFrame> {
    let saved = saved?;
    let numbers = [saved.x, saved.y, saved.width, saved.height];

    if !numbers.iter().all(|n| n.is_finite()) {
        return None;
    }

    if saved.width < f64::from(MIN_SIZE.0) || saved.height < f64::from(MIN_SIZE.1) {
        return None;
    }

    let on_screen = screens.iter().any(|area| {
        let across = (saved.x + saved.width).min(area.left + area.width) - saved.x.max(area.left);
        let down = (saved.y + saved.height).min(area.top + area.height) - saved.y.max(area.top);
        across >= VISIBLE.0 && down >= VISIBLE.1
    });

    on_screen.then_some(saved)
}

/// Where the window opens: the saved frame if it still fits a screen, else
/// 1200x800, no more than 90% of the main screen, centered on it.
pub fn opening(saved: Option<WindowFrame>, cx: &App) -> WindowBounds {
    let screens: Vec<Area> = cx
        .displays()
        .iter()
        .map(|display| area(display.bounds()))
        .collect();

    if let Some(frame) = restore(saved, &screens) {
        return WindowBounds::Windowed(Bounds::new(
            point(px(frame.x as f32), px(frame.y as f32)),
            size(px(frame.width as f32), px(frame.height as f32)),
        ));
    }

    let room = cx
        .primary_display()
        .map(|display| display.bounds().size)
        .unwrap_or_else(|| size(px(OPEN_SIZE.0), px(OPEN_SIZE.1)));
    let open: Size<Pixels> = size(
        px(OPEN_SIZE.0).min(room.width * SHARE),
        px(OPEN_SIZE.1).min(room.height * SHARE),
    );

    WindowBounds::Windowed(Bounds::centered(None, open, cx))
}

/// The frame to save for `bounds`: none unless the window is in its normal
/// state, as a maximized or full-screen one says nothing about where it was.
pub fn frame(bounds: WindowBounds) -> Option<WindowFrame> {
    let WindowBounds::Windowed(bounds) = bounds else {
        return None;
    };
    let area = area(bounds);

    Some(WindowFrame {
        x: area.left,
        y: area.top,
        width: area.width,
        height: area.height,
    })
}

fn area(bounds: Bounds<Pixels>) -> Area {
    Area {
        left: f64::from(f32::from(bounds.origin.x)),
        top: f64::from(f32::from(bounds.origin.y)),
        width: f64::from(f32::from(bounds.size.width)),
        height: f64::from(f32::from(bounds.size.height)),
    }
}
