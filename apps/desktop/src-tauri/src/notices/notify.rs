//! Notices as OS notifications. A click opens what a notice is about, its
//! chat or alert, in the command center; on macOS one that asks for approval
//! also has Allow and Deny. Opening or answering a chat or alert clears any
//! OS notifications still shown for it.
// Off macOS Allow/Deny actions are not shown on the banner, so the answer
// path goes unused there.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::{
    center::{self, CenterTarget},
    chat::approvals::{self, ChatAnswer},
    error::{DesktopError, Result},
    notices::work,
    thingy::{Decision, Thingy},
};
#[cfg(any(not(target_os = "macos"), test))]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(not(target_os = "macos"))]
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager, Runtime};
#[cfg(not(target_os = "macos"))]
use tauri_plugin_notification::NotificationExt;
use thingy_desktop_core::notices::{Ask, alert_target, click_target};
#[cfg(target_os = "macos")]
use thingy_desktop_core::notices::{Click, ask};
use thingy_proto::{ApiError, Notice};

/// The buttons on a notification that asks.
const ALLOW: &str = "Allow";
const DENY: &str = "Deny";

#[cfg(any(not(target_os = "macos"), test))]
/// Shown OS notifications that can be dismissed when their chat or alert is
/// opened, keyed by session id.
struct Delivered<T> {
    next: u64,
    by_session: HashMap<String, Vec<(u64, T)>>,
}

#[cfg(any(not(target_os = "macos"), test))]
impl<T> Default for Delivered<T> {
    fn default() -> Self {
        Self {
            next: 1,
            by_session: HashMap::new(),
        }
    }
}

#[cfg(any(not(target_os = "macos"), test))]
impl<T> Delivered<T> {
    fn record(&mut self, session: &str, item: T) -> u64 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        self.by_session
            .entry(session.to_owned())
            .or_default()
            .push((id, item));
        id
    }

    #[cfg(not(target_os = "macos"))]
    fn forget(&mut self, session: &str, id: u64) -> Option<T> {
        let entries = self.by_session.get_mut(session)?;
        let pos = entries.iter().position(|(entry_id, _)| *entry_id == id)?;
        let (_, item) = entries.swap_remove(pos);

        if entries.is_empty() {
            self.by_session.remove(session);
        }

        Some(item)
    }

    fn take_session(&mut self, session: &str) -> Vec<T> {
        self.by_session
            .remove(session)
            .map(|entries| entries.into_iter().map(|(_, item)| item).collect())
            .unwrap_or_default()
    }

    #[cfg(not(target_os = "macos"))]
    fn take_matching(&mut self, mut predicate: impl FnMut(&T) -> bool) -> Option<T> {
        let mut empty_key = None;
        let mut found = None;

        for (session, entries) in &mut self.by_session {
            if let Some(pos) = entries.iter().position(|(_, item)| predicate(item)) {
                found = Some(entries.swap_remove(pos).1);

                if entries.is_empty() {
                    empty_key = Some(session.clone());
                }

                break;
            }
        }

        if let Some(key) = empty_key {
            self.by_session.remove(&key);
        }

        found
    }
}

#[cfg(not(target_os = "macos"))]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A notification with nothing to answer or open.
pub fn text(app: &AppHandle, title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    mac::show(app, title, body, None);
    #[cfg(not(target_os = "macos"))]
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("showing a notice: {e}");
    }
}

/// Supply the bundled mark instead of relying on the system's cached app icon.
#[cfg(target_os = "macos")]
fn notification_icon(app: &AppHandle) -> Option<String> {
    match app.path().resolve(
        "notification-icon.png",
        tauri::path::BaseDirectory::Resource,
    ) {
        Ok(path) => Some(path.to_string_lossy().into_owned()),
        Err(e) => {
            log::warn!("resolving the notification icon: {e}");
            None
        }
    }
}

/// Shows `notice`, which opens its chat when clicked and, when it
/// asks for approval, answers it from Allow or Deny.
pub fn notice(app: &AppHandle, notice: &Notice) {
    show(app, notice, click_target(notice));
}

/// Shows `notice`, an alert the assistant raised on its own, which opens it
/// in the notifications pane when clicked.
pub fn alert(app: &AppHandle, notice: &Notice) {
    show(app, notice, alert_target(notice));
}

/// Removes any OS notifications still shown for `session`.
pub(crate) fn dismiss_session<R: Runtime>(app: &AppHandle<R>, session: &str) {
    if session.is_empty() {
        return;
    }

    #[cfg(target_os = "macos")]
    {
        let _ = app;
        mac::dismiss(session);
    }
    #[cfg(not(target_os = "macos"))]
    other::dismiss(app, session);
}

/// Starts hearing clicks on notifications, at launch. Off macOS each notice
/// listens as it shows.
pub(crate) fn listen(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    mac::listen(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

fn show(app: &AppHandle, notice: &Notice, target: CenterTarget) {
    #[cfg(target_os = "macos")]
    {
        let click = Click {
            session: notice.session_id.clone(),
            target,
            ask: ask(notice),
        };
        mac::show(app, &notice.title, &notice.body, Some(&click));
    }
    #[cfg(not(target_os = "macos"))]
    other::show(app, notice, target);
}

/// Opens `target` in the command center, from the main thread as the tray
/// does.
fn open(app: &AppHandle, target: CenterTarget) {
    let handle = app.clone();
    let opened = app.run_on_main_thread(move || {
        let pending = handle.state::<center::Pending>();

        if let Err(e) = center::open_on(&handle, &pending, target) {
            log::warn!("opening what a notification is about: {e}");
        }
    });

    if let Err(e) = opened {
        log::warn!("opening what a notification is about: {e}");
    }
}

/// Answers `ask` from a notification's button. A failure shows as another
/// notification, since nothing else is on screen; one already answered
/// elsewhere only goes to the log.
async fn answer(app: AppHandle, ask: Ask, allow: bool) {
    match send_answer(&app, ask, allow).await {
        Ok(()) => {}
        Err(DesktopError::Api(ApiError::Conflict { .. } | ApiError::NotFound {})) => {
            log::info!("a notification answered a question that no longer waits");
        }
        Err(e) => {
            log::warn!("answering from a notification: {e}");
            text(&app, "Thingy could not send your answer", &e.to_string());
        }
    }
}

async fn send_answer(app: &AppHandle, ask: Ask, allow: bool) -> Result<()> {
    let decision = if allow {
        Decision::Allow
    } else {
        Decision::Deny
    };
    let thingy = app.state::<Arc<Thingy>>().inner().clone();

    match ask {
        Ask::Turn { session, query_id } => {
            let answer = ChatAnswer {
                session,
                query_id,
                decision,
            };
            approvals::answer_chat(app, answer, None).await
        }
        // A withdrawn question is fine too: the work stopped or someone
        // answered it, and its resolved notice clears the card.
        Ask::Work { session, query_id } => work::answer(&thingy, &session, query_id, decision)
            .await
            .map(|_| ()),
    }
}

#[cfg(not(target_os = "macos"))]
mod other {
    use super::{Delivered, lock, open};
    use crate::center::CenterTarget;
    use std::sync::{
        LazyLock, Mutex, Once,
        atomic::{AtomicI32, Ordering},
    };
    use tauri::{AppHandle, Runtime};
    use tauri_plugin_notification::NotificationExt;
    use thingy_proto::Notice;

    struct Shown {
        id: i32,
        target: CenterTarget,
    }

    static DELIVERED: LazyLock<Mutex<Delivered<Shown>>> = LazyLock::new(Mutex::default);
    static NEXT_ID: AtomicI32 = AtomicI32::new(1);
    static LISTENING: Once = Once::new();

    pub(super) fn show(app: &AppHandle, notice: &Notice, target: CenterTarget) {
        LISTENING.call_once(|| {
            let handle = app.clone();

            if let Err(e) = app.notification().on_action(move |performed| {
                if performed.action_id() != "tap" {
                    return;
                }

                let Some(id) = performed.notification().map(|n| n.id()) else {
                    return;
                };

                if let Some(shown) = lock(&DELIVERED).take_matching(|item| item.id == id) {
                    open(&handle, shown.target);
                }
            }) {
                log::warn!("listening for notification clicks: {e}");
            }
        });

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let entry_id = lock(&DELIVERED).record(&notice.session_id, Shown { id, target });
        let builder = app
            .notification()
            .builder()
            .id(id)
            .title(&notice.title)
            .body(&notice.body);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let builder = {
            let session = notice.session_id.clone();
            builder.on_close(move || {
                lock(&DELIVERED).forget(&session, entry_id);
            })
        };
        let shown = builder.show();

        if let Err(e) = shown {
            lock(&DELIVERED).forget(&notice.session_id, entry_id);
            log::warn!("showing a notice: {e}");
        }
    }

    pub(super) fn dismiss<R: Runtime>(app: &AppHandle<R>, session: &str) {
        let ids: Vec<i32> = lock(&DELIVERED)
            .take_session(session)
            .into_iter()
            .map(|shown| shown.id)
            .collect();

        if ids.is_empty() {
            return;
        }

        if let Err(e) = app.notification().remove_active(ids) {
            log::warn!("removing a notice: {e}");
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    // `NSUserNotification` is deprecated, and is what shows a button beside
    // a notification without asking the user for permission first.
    #![allow(deprecated)]

    use super::{ALLOW, DENY, answer, notification_icon, open};
    use objc2::{
        AnyThread, DefinedClass, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, ProtocolObject},
    };
    use objc2_app_kit::NSImage;
    use objc2_foundation::{
        NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString, NSUserNotification,
        NSUserNotificationActivationType, NSUserNotificationCenter,
        NSUserNotificationCenterDelegate, ns_string,
    };
    use std::{sync::Once, thread, time::Duration};
    use tauri::AppHandle;
    use thingy_desktop_core::notices::Click;
    use uuid::Uuid;

    /// The `userInfo` key that holds a notification's `Click`.
    const CLICK: &str = "thingy";
    /// One retry after a short pause if a just-sent notification has not
    /// reached Notification Center's delivered list yet.
    const DELIVERY_RETRY: Duration = Duration::from_millis(200);

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements and `Delegate`
        // does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[ivars = AppHandle]
        struct Delegate;

        // SAFETY: `NSObjectProtocol` has no safety requirements.
        unsafe impl NSObjectProtocol for Delegate {}

        // SAFETY: the signatures are those of the protocol.
        unsafe impl NSUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:didActivateNotification:))]
            fn activated(
                &self,
                center: &NSUserNotificationCenter,
                notification: &NSUserNotification,
            ) {
                let allowed = notification.activationType()
                    == NSUserNotificationActivationType::ActionButtonClicked;
                let clicked = notification.activationType()
                    == NSUserNotificationActivationType::ContentsClicked;

                if let Some(click) = read(notification) {
                    match click.ask {
                        Some(ask) if allowed => {
                            tauri::async_runtime::spawn(answer(self.ivars().clone(), ask, true));
                        }
                        _ if clicked => open(self.ivars(), click.target),
                        _ => {}
                    }
                }

                center.removeDeliveredNotification(notification);
            }

            // macOS holds back the banner of the front app unless told to show
            // it. A chat on screen raises no notice, so the rest are news.
            #[unsafe(method(userNotificationCenter:shouldPresentNotification:))]
            fn should_present(
                &self,
                _center: &NSUserNotificationCenter,
                _notification: &NSUserNotification,
            ) -> bool {
                true
            }
        }

        impl Delegate {
            // Private, so not in the protocol: it reports the close button.
            #[unsafe(method(userNotificationCenter:didDismissAlert:))]
            fn dismissed(
                &self,
                center: &NSUserNotificationCenter,
                notification: &NSUserNotification,
            ) {
                if let Some(ask) = read(notification).and_then(|click| click.ask) {
                    tauri::async_runtime::spawn(answer(self.ivars().clone(), ask, false));
                }

                center.removeDeliveredNotification(notification);
            }
        }
    );

    /// Hears clicks on notifications, those an earlier run showed included.
    pub(super) fn listen(app: &AppHandle) {
        static LISTENING: Once = Once::new();

        LISTENING.call_once(|| {
            sender(app);
            let delegate = Delegate::alloc().set_ivars(app.clone());
            // SAFETY: `init` is the initializer of `NSObject`.
            let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
            let center = NSUserNotificationCenter::defaultUserNotificationCenter();
            // SAFETY: the center does not retain its delegate, so it is leaked
            // below and lives as long as the app.
            unsafe { center.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
            std::mem::forget(delegate);
        });
    }

    pub(super) fn show(app: &AppHandle, title: &str, body: &str, click: Option<&Click>) {
        listen(app);
        let notification = NSUserNotification::new();
        // Without one, notices with the same text replace each other.
        notification.setIdentifier(Some(&NSString::from_str(&Uuid::new_v4().to_string())));
        notification.setTitle(Some(&NSString::from_str(title)));
        notification.setInformativeText(Some(&NSString::from_str(body)));
        notification.setHasActionButton(false);

        if let Some(icon) = notification_icon(app)
            && let Some(image) =
                NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(&icon))
        {
            set_private(&notification, ns_string!("_identityImage"), &image);
            set_private(
                &notification,
                ns_string!("_identityImageHasBorder"),
                &NSNumber::new_bool(false),
            );
        }

        if let Some(click) = click {
            attach(&notification, click);

            if click.ask.is_some() {
                notification.setHasActionButton(true);
                notification.setActionButtonTitle(&NSString::from_str(ALLOW));
                notification.setOtherButtonTitle(&NSString::from_str(DENY));
                set_private(
                    &notification,
                    ns_string!("_showsButtons"),
                    &NSNumber::new_bool(true),
                );
            }
        }

        NSUserNotificationCenter::defaultUserNotificationCenter()
            .deliverNotification(&notification);
    }

    /// Sets a property `NSUserNotification` has but does not declare.
    fn set_private(notification: &NSUserNotification, key: &NSString, value: &AnyObject) {
        // SAFETY: the keys used here are properties that take these values.
        let () = unsafe { msg_send![notification, setValue: value, forKey: key] };
    }

    fn attach(notification: &NSUserNotification, click: &Click) {
        let json = match serde_json::to_string(click) {
            Ok(json) => NSString::from_str(&json),
            Err(e) => {
                log::warn!("keeping what a notification opens: {e}");
                return;
            }
        };
        let value: &AnyObject = &json;
        let info = NSDictionary::from_slices(&[&*NSString::from_str(CLICK)], &[value]);
        // SAFETY: a dictionary of strings is a property list, as required.
        unsafe { notification.setUserInfo(Some(&info)) };
    }

    fn read(notification: &NSUserNotification) -> Option<Click> {
        let json = notification
            .userInfo()?
            .objectForKey(&NSString::from_str(CLICK))?
            .downcast::<NSString>()
            .ok()?;

        serde_json::from_str(&json.to_string())
            .inspect_err(|e| log::warn!("reading what a notification opens: {e}"))
            .ok()
    }

    pub(super) fn dismiss(session: &str) {
        let session = session.to_owned();
        let spawned = thread::Builder::new()
            .name("notification-dismiss".into())
            .spawn(move || {
                remove_session(&session);
                thread::sleep(DELIVERY_RETRY);
                remove_session(&session);
            });

        if let Err(e) = spawned {
            log::warn!("removing a notice: {e}");
        }
    }

    fn remove_session(session: &str) {
        let center = NSUserNotificationCenter::defaultUserNotificationCenter();

        for item in center.deliveredNotifications() {
            if read(&item).is_some_and(|click| click.session == session) {
                center.removeDeliveredNotification(&item);
            }
        }
    }

    /// Registering the class checks its methods against the protocol.
    #[cfg(test)]
    pub(super) fn register_delegate() {
        let _ = <Delegate as objc2::ClassType>::class();
    }

    /// Notifications come from Thingy; from Terminal in development, where
    /// Thingy has no bundle.
    fn sender(app: &AppHandle) {
        let identifier = app.config().identifier.clone();
        let id = if tauri::is_dev() {
            "com.apple.Terminal"
        } else {
            identifier.as_str()
        };

        if let Err(e) = mac_notification_sys::set_application(id) {
            log::debug!("naming the app notifications come from: {e}");
        }
    }
}
