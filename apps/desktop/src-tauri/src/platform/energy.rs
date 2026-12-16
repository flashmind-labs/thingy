//! Resource sampling for battery profiling, done by the core
//! (`platform::energy`), with how the windows are in use.

use tauri::{AppHandle, Manager};
use thingy_desktop_core::platform::energy::{self, Context};

pub(crate) struct Sampling(tauri::async_runtime::JoinHandle<()>);

impl Sampling {
    pub(crate) fn stop(&self) {
        self.0.abort();
    }
}

impl Drop for Sampling {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn start(app: AppHandle) -> Option<Sampling> {
    let sampling = energy::sampling(move || context(&app))?;
    Some(Sampling(tauri::async_runtime::spawn(sampling)))
}

fn context(app: &AppHandle) -> Context {
    let mut visible = false;

    // The avatar is up most of the time; it alone is not Thingy in use.
    for window in app.webview_windows().into_values() {
        if window.label() == crate::voice::avatar::LABEL {
            continue;
        }

        if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false) {
            visible = true;

            if window.is_focused().unwrap_or(false) {
                return Context::Foreground;
            }
        }
    }

    if visible {
        Context::Visible
    } else {
        Context::Hidden
    }
}
