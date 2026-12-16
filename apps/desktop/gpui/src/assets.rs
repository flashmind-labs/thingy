//! What the app bundles: its icons and fonts, ahead of the icons
//! gpui-component draws with.

use crate::ui::Icon;
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;
use strum::IntoEnumIterator;

/// IBM Plex Mono, the skins' `--mono`, made from the Tauri app's WOFF2 files
/// (the Latin and Latin Extended sets in one). Under the SIL Open Font
/// License, beside it.
pub const FONTS: &[&[u8]] = &[include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf")];

/// Where the app's icons are, as `svg().path()` takes them.
pub const ICONS: &str = "thingy/icons/";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix(ICONS) {
            Some(name) => Ok(Icon::iter()
                .find(|icon| Into::<&str>::into(icon) == name.trim_end_matches(".svg"))
                .map(|icon| Cow::Borrowed(icon.svg().as_bytes()))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut found = gpui_kit::assets::Assets.list(path)?;

        if ICONS.starts_with(path) || path.starts_with(ICONS) {
            found.extend(Icon::iter().map(|icon| icon.path()));
        }

        Ok(found)
    }
}
