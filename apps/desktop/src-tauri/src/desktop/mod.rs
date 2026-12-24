//! The assistant using this Mac: the app dials its server's desktop link
//! and serves the sessions the server opens on it (`thingy_desktop_core::desktop`),
//! with the overlay that shows the work and offers Stop. Only a Mac dials;
//! elsewhere the commands answer that nothing is running.

pub(crate) mod commands;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod link;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod overlay;
#[cfg(any(target_os = "android", target_os = "ios"))]
#[allow(dead_code)]
mod overlay {
    use std::marker::PhantomData;
    use tauri::{AppHandle, Runtime};
    use thingy_desktop_core::desktop::{Overlay, Place, SessionId, hands::Spot};
    use thingy_proto::desktop::{Held, Permission};

    pub(crate) const ACCESS_EVENT: &str = "desktop-access";

    pub(crate) struct ScreenOverlay<R: Runtime>(PhantomData<fn() -> R>);

    impl<R: Runtime> ScreenOverlay<R> {
        pub(crate) fn new(_app: AppHandle<R>) -> Self {
            Self(PhantomData)
        }
        pub(crate) fn goal(&self) -> Option<String> {
            None
        }
        pub(crate) fn needed(&self) -> Vec<Permission> {
            Vec::new()
        }
    }

    impl<R: Runtime> Overlay for ScreenOverlay<R> {
        fn begin(&self, _id: SessionId, _goal: &str) {}
        fn point(&self, _at: Spot) {}
        fn end(&self, _id: SessionId) {}
        fn missing(&self, _permission: Permission) {}
        fn stopped(&self) {}
        fn held(&self, _held: Option<Held>) {}
        fn working(&self, _place: Place) {}
    }
}

pub(crate) use link::DesktopLink;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) use overlay::{ACCESS_EVENT, STRIP, ScreenOverlay};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) use overlay::{ACCESS_EVENT, ScreenOverlay};
#[cfg(target_os = "macos")]
pub(crate) use overlay::{make_windows, screens_changed};
pub(crate) use thingy_desktop_core::desktop::{Desktop, chrome, hands, serve, watch};
#[cfg(target_os = "macos")]
use thingy_desktop_core::desktop::{escape, takeover};
