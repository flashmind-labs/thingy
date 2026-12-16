//! Live mode's `Shell`, answered by the Tauri app through its `AppHandle`.

use super::avatar;
use crate::{bar, desktop::Desktop, notices::notify};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};
use thingy_desktop_core::voice::Shell;
use thingy_proto::Notice;

/// The Tauri app's windows, as live mode asks for them.
pub(crate) struct AppShell(pub(crate) AppHandle);

impl Shell for AppShell {
    fn bar_open(&self) -> bool {
        bar::is_open(&self.0)
    }

    fn bar_focused(&self) -> bool {
        bar::is_focused(&self.0)
    }

    fn show_bar(&self, view: Option<&str>) {
        bar::show(&self.0, view);
    }

    fn show_bar_for_avatar(&self) {
        bar::show_for_avatar(&self.0);
    }

    fn toggle_bar(&self) {
        bar::toggle(&self.0);
    }

    fn dismiss_bar(&self) {
        bar::dismiss(&self.0);
    }

    fn put_away_bar(&self) {
        bar::put_away(&self.0);
    }

    fn show_avatar(&self) -> anyhow::Result<()> {
        Ok(avatar::show(&self.0)?)
    }

    fn rest_avatar(&self) {
        avatar::rest(&self.0);
    }

    fn dock_avatar(&self) -> anyhow::Result<()> {
        Ok(avatar::dock(&self.0)?)
    }

    fn undock_avatar(&self) {
        avatar::undock(&self.0);
    }

    fn notify(&self, notice: &Notice) {
        notify::notice(&self.0, notice);
    }

    fn notify_text(&self, title: &str, body: &str) {
        notify::text(&self.0, title, body);
    }

    fn run_on_main(&self, run: Box<dyn FnOnce() + Send>) -> anyhow::Result<()> {
        Ok(self.0.run_on_main_thread(run)?)
    }

    fn cache_dir(&self) -> anyhow::Result<PathBuf> {
        Ok(self.0.path().app_cache_dir()?)
    }

    fn desktop(&self) -> Option<Arc<Desktop>> {
        self.0
            .try_state::<Arc<Desktop>>()
            .map(|desktop| desktop.inner().clone())
    }
}
