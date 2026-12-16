//! How this app's windows look and where they were: the appearance, the
//! zoom and the main window's frame, in the core's `Saved`.
//!
//! The Tauri app's `state.json` is only read while both apps exist, so this
//! app keeps its own copy beside it in `gpui/state.json`, started from the
//! Tauri app's on the first launch. At cutover it takes over the real one.

use gpui_kit::{App, BorrowAppContext, Global};
use std::{fs, path::Path};
use thingy_desktop_core::state::{Saved, StateFile};

pub struct Prefs {
    file: StateFile,
    saved: Saved,
}

impl Global for Prefs {}

impl Prefs {
    /// This app's copy in data folder `dir`, or the Tauri app's state when
    /// it has none yet.
    pub fn load(dir: &Path) -> Self {
        let own = dir.join("gpui");

        if let Err(e) = fs::create_dir_all(&own) {
            log::warn!("making {}: {e}", own.display());
        }

        let path = own.join("state.json");
        let saved = match path.exists() {
            true => StateFile::new(path.clone()).load(),
            false => StateFile::read_only(dir.join("state.json")).load(),
        };

        Self {
            file: StateFile::new(path),
            saved,
        }
    }

    /// Defaults kept in memory, for the gallery.
    pub fn in_memory() -> Self {
        Self {
            file: StateFile::read_only(Default::default()),
            saved: Saved::default(),
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn saved(&self) -> &Saved {
        &self.saved
    }

    /// Changes the saved state and writes it.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut Saved)) {
        cx.update_global::<Self, _>(|prefs, _| {
            change(&mut prefs.saved);
            prefs.file.save(&prefs.saved);
        });
    }
}
