//! Thingy lives in the menu bar. While its window is up it also sits in the
//! Dock and Cmd-Tab, and leaves them once the window closes or the app
//! hides (`center/window.rs` in the Tauri app).

use gpui_kit::{ActivationPolicy, App};

pub(super) fn init(cx: &mut App) {
    #[cfg(target_os = "macos")]
    leave_on_hide(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// Into the Dock, and to the front.
pub(super) fn join(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
}

/// Back to the menu bar only.
pub(super) fn leave(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Accessory);
}

/// The shell hides the app for Cmd-W and Hide Thingy, so the app leaves the
/// Dock when AppKit says it hid.
#[cfg(target_os = "macos")]
fn leave_on_hide(cx: &mut App) {
    use block2::RcBlock;
    use futures::{StreamExt, channel::mpsc};
    use objc2_app_kit::NSApplicationDidHideNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSOperationQueue};
    use std::ptr::NonNull;

    let (sender, mut hidden) = mpsc::unbounded::<()>();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = sender.unbounded_send(());
    });
    // SAFETY: the name is AppKit's constant, read on the main thread after
    // AppKit loaded; the block only sends on a channel.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidHideNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &block,
        )
    };
    // Observed for as long as the app runs.
    std::mem::forget(observer);

    cx.spawn(async move |cx| {
        while hidden.next().await.is_some() {
            cx.update(leave);
        }
    })
    .detach();
}
