//! Thingy desktop drawn with GPUI: the same windows as the Tauri app, native
//! and fast. It grows beside the Tauri app until it does all that one does;
//! `docs/gpui-migration.md` on a dev machine has the plan.

mod assets;
mod connect;
mod gallery;
mod link;
mod markdown;
mod openui;
mod prefs;
mod preview;
mod report;
mod shell;
mod system;
mod theme;
mod ui;

use gallery::Gallery;
use gpui_kit::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use link::Link;
use prefs::Prefs;
use preview::{Preview, Shown};
use shell::Center;
use std::{borrow::Cow, rc::Rc};
use theme::{Detail, SkinId, Tokens};
use thingy_desktop_core::state::{self, Saved};

fn main() -> anyhow::Result<()> {
    env_logger_init();
    // `--gallery` shows the base pieces instead, `--openui` the OpenUI
    // blocks and `--markdown` the reply renderer; none needs an assistant.
    let has = |flag: &str| std::env::args().any(|arg| arg == flag);
    let showcase = if has("--markdown") {
        Showcase::Markdown
    } else if has("--openui") {
        Showcase::OpenUi
    } else {
        Showcase::Pieces
    };
    let (link, prefs) = match has("--gallery") || showcase != Showcase::Pieces {
        true => (None, Prefs::in_memory()),
        false => (Some(Link::start()?), Prefs::load(&link::data_dir()?)),
    };

    // `--report` and `--connect` show that view alone.
    let shown = std::env::args().find_map(|arg| match arg.as_str() {
        "--report" => Some(Shown::Report),
        "--connect" => Some(Shown::Connect),
        _ => None,
    });
    let app = gpui_kit::application().with_assets(assets::Assets);
    // The app lives in the menu bar; the views shown alone are plain windows.
    let (app, launch) = match link.is_some() && shown.is_none() {
        true => {
            let (app, launch) = system::prepare(app);
            (app, Some(launch))
        }
        false => (app, None),
    };

    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        cx.set_global(prefs);
        setup(
            cx,
            link,
            Opening {
                showcase,
                shown,
                launch,
            },
        );
    });

    Ok(())
}

/// What the app opens at launch.
struct Opening {
    showcase: Showcase,
    /// A view shown alone, with the assistant.
    shown: Option<Shown>,
    /// How the app started, when it runs as itself.
    launch: Option<system::Launch>,
}

/// What a window that needs no assistant shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Showcase {
    Pieces,
    OpenUi,
    Markdown,
}

fn setup(cx: &mut App, link: Option<Link>, opening: Opening) {
    let Opening {
        showcase,
        shown,
        launch,
    } = opening;
    let fonts = assets::FONTS
        .iter()
        .map(|font| Cow::Borrowed(*font))
        .collect();

    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::warn!("loading the bundled fonts: {e:#}");
    }

    let installed = cx.text_system().all_font_names();
    // The gallery opens in the default skin; its buttons switch it.
    let (skin, detail) = appearance(Prefs::global(cx).saved());

    if link.is_some() {
        shell::apply_zoom(cx);
    }

    Tokens::resolve(skin, detail, &installed).install(cx);
    let title = if link.is_some() {
        "Thingy"
    } else {
        "Thingy gallery"
    };

    let linked = link.is_some();
    let options = move |cx: &mut App| WindowOptions {
        window_bounds: Some(match linked {
            true => shell::opening(Prefs::global(cx).saved().window, cx),
            false => WindowBounds::Windowed(Bounds::centered(None, size(px(1200.), px(800.)), cx)),
        }),
        window_min_size: Some(size(px(shell::MIN_SIZE.0), px(shell::MIN_SIZE.1))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_id: Some("com.flashmind.thingy.gpui".into()),
        ..Default::default()
    };

    match link {
        Some(link) => {
            cx.set_global(link);
            shell::init(cx);

            match (shown, launch) {
                (Some(shown), _) => gpui_kit::open_window(options(cx), cx, move |window, cx| {
                    cx.new(|cx| Preview::new(shown, window, cx))
                })
                .detach_and_log_err(cx),
                (None, Some(launch)) => {
                    // The window opens at launch, or later from the menu bar
                    // when the app started as a login item.
                    let open_main: system::OpenMain = Rc::new(move |cx: &mut App| {
                        let opening = gpui_kit::open_window(options(cx), cx, |window, cx| {
                            cx.new(|cx| Center::new(window, cx))
                        });
                        cx.spawn(async move |_| Ok(opening.await?.0))
                    });
                    system::init(cx, launch, open_main);
                    return;
                }
                (None, None) => gpui_kit::open_window(options(cx), cx, |window, cx| {
                    cx.new(|cx| Center::new(window, cx))
                })
                .detach_and_log_err(cx),
            }
        }
        None if showcase == Showcase::OpenUi => {
            gpui_kit::open_window(options(cx), cx, |window, cx| {
                cx.new(|cx| openui::OpenUiGallery::new(window, cx))
            })
            .detach_and_log_err(cx)
        }
        None if showcase == Showcase::Markdown => {
            gpui_kit::open_window(options(cx), cx, |window, cx| {
                cx.new(|cx| markdown::MarkdownGallery::new(window, cx))
            })
            .detach_and_log_err(cx)
        }
        None => gpui_kit::open_window(options(cx), cx, |window, cx| {
            cx.new(|cx| Gallery::new(window, cx))
        })
        .detach_and_log_err(cx),
    }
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
