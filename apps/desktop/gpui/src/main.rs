//! Thingy desktop drawn with GPUI: the same windows as the Tauri app, native
//! and fast. It grows beside the Tauri app until it does all that one does;
//! `docs/gpui-migration.md` on a dev machine has the plan.

mod assets;
mod center;
mod link;
mod theme;
mod ui;

use center::Center;
use gpui_kit::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use link::Link;
use std::borrow::Cow;
use theme::{Detail, SkinId, Tokens};
use thingy_desktop_core::state::{self, Saved};

/// The main window's first size and its smallest (`center/window.rs`).
const OPEN_SIZE: (f32, f32) = (1200., 800.);
const MIN_SIZE: (f32, f32) = (720., 520.);

fn main() -> anyhow::Result<()> {
    env_logger_init();
    let link = Link::start()?;

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            setup(cx, link);
        });

    Ok(())
}

fn setup(cx: &mut App, link: Link) {
    let fonts = assets::FONTS
        .iter()
        .map(|font| Cow::Borrowed(*font))
        .collect();

    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::warn!("loading the bundled fonts: {e:#}");
    }

    let installed = cx.text_system().all_font_names();
    let (skin, detail) = appearance(link.saved());
    Tokens::resolve(skin, detail, &installed).install(cx);
    cx.set_global(link);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(OPEN_SIZE.0), px(OPEN_SIZE.1)),
            cx,
        ))),
        window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
        titlebar: Some(TitlebarOptions {
            title: Some("Thingy".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_id: Some("com.flashmind.thingy.gpui".into()),
        ..Default::default()
    };

    gpui_kit::open_window(options, cx, |_, cx| cx.new(Center::new)).detach_and_log_err(cx);
    cx.activate(true);
}

/// The skin and detail the Tauri app saved, the defaults for what it has
/// not or names a skin this app does not know.
fn appearance(saved: &Saved) -> (SkinId, Detail) {
    let appearance = &saved.appearance;
    let skin = appearance
        .skin
        .as_ref()
        .and_then(|id| id.as_ref().parse().ok())
        .unwrap_or_default();
    let detail = match appearance.detail.unwrap_or_default() {
        state::Detail::Simple => Detail::Simple,
        state::Detail::Full => Detail::Full,
    };

    (skin, detail)
}

/// Logs to stderr at `RUST_LOG`, warnings by default.
fn env_logger_init() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
}
