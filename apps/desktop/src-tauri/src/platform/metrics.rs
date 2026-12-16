//! The windows' timings and UI samples, recorded by the core
//! (`platform::metrics`), which also keeps the snapshots.

use tauri::{AppHandle, Manager};
use thingy_desktop_core::platform::metrics::{self, Timing, UiBatch};

pub(crate) use thingy_desktop_core::platform::metrics::Metrics;

#[tauri::command]
pub(crate) fn desktop_trace_enabled() -> bool {
    metrics::trace_enabled()
}

/// Records a small batch so timing a call never recursively times itself.
#[tauri::command]
pub(crate) fn desktop_timings(samples: Vec<Timing>) {
    metrics::record_timings(samples);
}

/// Merges a webview's UI batch into the app's metrics, the ones `beep_metrics` reads.
#[tauri::command]
pub(crate) fn desktop_ui_metrics(app: AppHandle, batch: UiBatch) {
    metrics::merge_ui(&batch);

    if let Some(kept) = app.try_state::<Metrics>() {
        // Writing the snapshot blocks: off the main thread.
        let kept = kept.inner().clone();
        tauri::async_runtime::spawn_blocking(move || kept.write_snapshot());
    }
}
