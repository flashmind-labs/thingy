//! What live mode asks of the windows around it: the bar, the avatar,
//! notifications, the main thread and the linked Mac. The Tauri app answers
//! through its `AppHandle`; another shell answers with its own windows.

use super::avatar;
use crate::{bar, desktop::Desktop, notices::notify};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};
use thingy_proto::Notice;

pub trait Shell: Send + Sync + 'static {
    fn bar_open(&self) -> bool;
    fn bar_focused(&self) -> bool;
    /// Shows the bar, on `view` when given.
    fn show_bar(&self, view: Option<&str>);
    /// Shows the bar with the avatar beside it.
    fn show_bar_for_avatar(&self);
    fn toggle_bar(&self);
    fn dismiss_bar(&self);
    /// Hides the bar without the hide counting as the user's.
    fn put_away_bar(&self);
    fn show_avatar(&self) -> anyhow::Result<()>;
    /// The avatar goes back to how it rests.
    fn rest_avatar(&self);
    /// Docks the avatar at the top of the screen, for live mode.
    fn dock_avatar(&self) -> anyhow::Result<()>;
    fn undock_avatar(&self);
    /// Shows `notice` as a notification.
    fn notify(&self, notice: &Notice);
    fn notify_text(&self, title: &str, body: &str);
    /// Runs `run` on the main thread, where AppKit lives.
    fn run_on_main(&self, run: Box<dyn FnOnce() + Send>) -> anyhow::Result<()>;
    /// Where live mode keeps the sound it plays.
    fn cache_dir(&self) -> anyhow::Result<PathBuf>;
    /// The link that lets the assistant use this Mac, once it is up.
    fn desktop(&self) -> Option<Arc<Desktop>>;
}

impl Shell for AppHandle {
    fn bar_open(&self) -> bool {
        bar::is_open(self)
    }

    fn bar_focused(&self) -> bool {
        bar::is_focused(self)
    }

    fn show_bar(&self, view: Option<&str>) {
        bar::show(self, view);
    }

    fn show_bar_for_avatar(&self) {
        bar::show_for_avatar(self);
    }

    fn toggle_bar(&self) {
        bar::toggle(self);
    }

    fn dismiss_bar(&self) {
        bar::dismiss(self);
    }

    fn put_away_bar(&self) {
        bar::put_away(self);
    }

    fn show_avatar(&self) -> anyhow::Result<()> {
        Ok(avatar::show(self)?)
    }

    fn rest_avatar(&self) {
        avatar::rest(self);
    }

    fn dock_avatar(&self) -> anyhow::Result<()> {
        Ok(avatar::dock(self)?)
    }

    fn undock_avatar(&self) {
        avatar::undock(self);
    }

    fn notify(&self, notice: &Notice) {
        notify::notice(self, notice);
    }

    fn notify_text(&self, title: &str, body: &str) {
        notify::text(self, title, body);
    }

    fn run_on_main(&self, run: Box<dyn FnOnce() + Send>) -> anyhow::Result<()> {
        Ok(self.run_on_main_thread(run)?)
    }

    fn cache_dir(&self) -> anyhow::Result<PathBuf> {
        Ok(self.path().app_cache_dir()?)
    }

    fn desktop(&self) -> Option<Arc<Desktop>> {
        self.try_state::<Arc<Desktop>>()
            .map(|desktop| desktop.inner().clone())
    }
}
