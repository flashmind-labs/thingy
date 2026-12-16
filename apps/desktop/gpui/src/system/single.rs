//! One copy at a time. macOS opens a bundle once, and hands links and a
//! second open to the copy running; this covers the binary started another
//! way, such as by the login item while the app already runs.

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_foundation::NSBundle;

/// Brings up the copy already running, if there is one, and exits.
pub(super) fn hand_over() {
    let Some(id) = NSBundle::mainBundle().bundleIdentifier() else {
        // Not a bundle: a development build runs as many times as asked.
        return;
    };
    let me = std::process::id();
    let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    let other = running
        .iter()
        .find(|app| u32::try_from(app.processIdentifier()).is_ok_and(|pid| pid != me));

    if let Some(other) = other {
        log::info!("Thingy already runs; bringing it up");
        other.activateWithOptions(NSApplicationActivationOptions::empty());
        std::process::exit(0);
    }
}
