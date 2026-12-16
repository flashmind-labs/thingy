//! Updates through Sparkle, which checks the feed, shows its own windows,
//! verifies downloads and installs them. The bundle carries
//! `Sparkle.framework` and a feed (`SUFeedURL`) only when the packaging
//! script was given them; the app loads the framework at launch, so a build
//! without it runs and only says it cannot update.

use super::notify;
use gpui_kit::{App, Global};
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_foundation::{NSBundle, NSString, ns_string};
use std::ptr;

/// Sparkle's controller, which checks on its own schedule once started.
struct Sparkle(Retained<AnyObject>);

impl Global for Sparkle {}

pub(super) fn start(cx: &mut App) {
    if cfg!(debug_assertions) {
        return;
    }

    match controller() {
        Some(controller) => cx.set_global(Sparkle(controller)),
        None => log::info!("no updater in this build"),
    }
}

/// "Check for Updates": Sparkle's window says what it found.
pub(super) fn check(cx: &mut App) {
    let Some(Sparkle(controller)) = cx.try_global::<Sparkle>() else {
        notify::text(cx, "Updates require an installed Thingy app", "");
        return;
    };

    // SAFETY: `checkForUpdates:` takes any sender, here none, and runs on
    // the main thread as the menu's handler does.
    unsafe {
        let _: () = msg_send![&**controller, checkForUpdates: ptr::null_mut::<AnyObject>()];
    }
}

/// Loads `Sparkle.framework` from the bundle and starts its standard
/// controller, if the bundle has the framework and a feed.
fn controller() -> Option<Retained<AnyObject>> {
    let main = NSBundle::mainBundle();
    main.objectForInfoDictionaryKey(ns_string!("SUFeedURL"))?;
    let frameworks = main.privateFrameworksPath()?;
    let path = NSString::from_str(&format!("{frameworks}/Sparkle.framework"));
    let sparkle = NSBundle::bundleWithPath(&path)?;

    // SAFETY: loading runs the framework's initializers; Sparkle's are
    // safe to run on the main thread, where this is.
    if !unsafe { sparkle.load() } {
        log::warn!("Sparkle.framework would not load");
        return None;
    }

    let class = AnyClass::get(c"SPUStandardUpdaterController")?;
    // SAFETY: Sparkle 2's designated initializer; nil delegates take the
    // defaults. It returns a retained object, or nil when it fails.
    unsafe {
        let allocated: *mut AnyObject = msg_send![class, alloc];
        let controller: *mut AnyObject = msg_send![
            allocated,
            initWithStartingUpdater: Bool::YES,
            updaterDelegate: ptr::null_mut::<AnyObject>(),
            userDriverDelegate: ptr::null_mut::<AnyObject>()
        ];
        Retained::from_raw(controller)
    }
}
