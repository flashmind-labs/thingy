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
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tauri::{AppHandle, Manager, Runtime};
#[cfg(not(target_os = "macos"))]
use tauri_plugin_notification::NotificationExt;
use thingy_desktop_core::notices::{Ask, alert_target, click_target};
use thingy_proto::{ApiError, Notice};

/// The buttons on a notification that asks.
const ALLOW: &str = "Allow";
const DENY: &str = "Deny";

/// Shown OS notifications that can be dismissed when their chat or alert is
/// opened, keyed by session id.
struct Delivered<T> {
    next: u64,
    by_session: HashMap<String, Vec<(u64, T)>>,
}

impl<T> Default for Delivered<T> {
    fn default() -> Self {
        Self {
            next: 1,
            by_session: HashMap::new(),
        }
    }
}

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

    #[cfg(any(test, not(target_os = "macos")))]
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A notification with nothing to answer or open.
pub fn text(app: &AppHandle, title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    let shown = mac::text(app, title, body);
    #[cfg(not(target_os = "macos"))]
    let shown = app.notification().builder().title(title).body(body).show();

    if let Err(e) = shown {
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

fn show(app: &AppHandle, notice: &Notice, target: CenterTarget) {
    #[cfg(target_os = "macos")]
    mac::show(app, notice, target);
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
        let session = notice.session_id.clone();
        let shown = app
            .notification()
            .builder()
            .id(id)
            .title(&notice.title)
            .body(&notice.body)
            .on_close(move || {
                lock(&DELIVERED).forget(&session, entry_id);
            })
            .show();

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
    use super::{ALLOW, DENY, Delivered, answer, lock, notification_icon, open};
    use crate::center::CenterTarget;
    use mac_notification_sys::{
        MainButton, Notification, NotificationResponse, error::NotificationResult,
    };
    use std::{
        sync::{
            LazyLock, Mutex, Once,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::Duration,
    };
    use tauri::AppHandle;
    use thingy_desktop_core::notices::ask;
    use thingy_proto::Notice;

    /// Notifications waiting for a click at once. Each holds a thread until
    /// it is clicked or cleared from Notification Center; past this many a
    /// notice shows without a click.
    const WAITERS: usize = 16;
    /// One retry after a short pause if a just-sent notification has not
    /// reached Notification Center's delivered list yet.
    const DELIVERY_RETRY: Duration = Duration::from_millis(200);

    static WAITING: AtomicUsize = AtomicUsize::new(0);
    static DELIVERED: LazyLock<Mutex<Delivered<Shown>>> = LazyLock::new(Mutex::default);

    struct Shown {
        title: String,
        body: String,
    }

    /// One tracked entry in `DELIVERED`, forgotten when dropped.
    struct Track {
        session: String,
        id: u64,
    }

    impl Track {
        fn start(session: &str, title: &str, body: &str) -> Option<Self> {
            if session.is_empty() {
                return None;
            }

            let id = lock(&DELIVERED).record(
                session,
                Shown {
                    title: title.to_owned(),
                    body: body.to_owned(),
                },
            );
            Some(Self {
                session: session.to_owned(),
                id,
            })
        }
    }

    impl Drop for Track {
        fn drop(&mut self) {
            lock(&DELIVERED).forget(&self.session, self.id);
        }
    }

    /// One of `WAITERS`, given back when dropped.
    struct Slot;

    impl Slot {
        fn take() -> Option<Self> {
            // Past the cap the slot is handed straight back.
            if WAITING.fetch_add(1, Ordering::Relaxed) >= WAITERS {
                WAITING.fetch_sub(1, Ordering::Relaxed);
                return None;
            }

            Some(Self)
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            WAITING.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// What the user did with a notification.
    enum Reply {
        Open,
        Answer(bool),
        Nothing,
    }

    fn reply(response: NotificationResponse, asks: bool) -> Reply {
        match response {
            NotificationResponse::Click => Reply::Open,
            NotificationResponse::ActionButton(title) if asks && title == ALLOW => {
                Reply::Answer(true)
            }
            NotificationResponse::CloseButton(title) if asks && title == DENY => {
                Reply::Answer(false)
            }
            _ => Reply::Nothing,
        }
    }

    pub(super) fn show(app: &AppHandle, notice: &Notice, target: CenterTarget) {
        let Some(slot) = Slot::take() else {
            if !notice.session_id.is_empty() {
                lock(&DELIVERED).record(
                    &notice.session_id,
                    Shown {
                        title: notice.title.clone(),
                        body: notice.body.clone(),
                    },
                );
            }

            return super::text(app, &notice.title, &notice.body);
        };
        let asked = ask(notice);
        let track = Track::start(&notice.session_id, &notice.title, &notice.body);
        let title = notice.title.clone();
        let body = notice.body.clone();
        let handle = app.clone();
        let spawned = thread::Builder::new()
            .name("notification".into())
            .spawn(move || {
                let _slot = slot;
                let _track = track;
                let asks = asked.is_some();
                let response = match deliver(&handle, &title, &body, asks) {
                    Ok(response) => response,
                    Err(e) => {
                        log::warn!("showing a notice: {e}");
                        return;
                    }
                };

                match (reply(response, asks), asked) {
                    (Reply::Open, _) => open(&handle, target),
                    (Reply::Answer(allow), Some(ask)) => {
                        tauri::async_runtime::spawn(answer(handle, ask, allow));
                    }
                    _ => {}
                }
            });
        if let Err(e) = spawned {
            log::warn!("waiting on a notification: {e}");
            super::text(app, &notice.title, &notice.body);
        }
    }

    pub(super) fn dismiss(session: &str) {
        let mut remaining = lock(&DELIVERED).take_session(session);

        if remaining.is_empty() {
            return;
        }

        let spawned = thread::Builder::new()
            .name("notification-dismiss".into())
            .spawn(move || {
                remove_matching(&mut remaining);

                if !remaining.is_empty() {
                    thread::sleep(DELIVERY_RETRY);
                    remove_matching(&mut remaining);
                }
            });

        if let Err(e) = spawned {
            log::warn!("removing a notice: {e}");
        }
    }

    #[allow(deprecated)]
    fn remove_matching(remaining: &mut Vec<Shown>) {
        use objc2_foundation::NSUserNotificationCenter;

        let center = NSUserNotificationCenter::defaultUserNotificationCenter();
        let delivered = center.deliveredNotifications();

        for i in 0..delivered.count() {
            let item = delivered.objectAtIndex(i);
            let title = item.title().map(|s| s.to_string()).unwrap_or_default();
            let body = item
                .informativeText()
                .map(|s| s.to_string())
                .unwrap_or_default();

            if let Some(at) = remaining
                .iter()
                .position(|shown| shown.title == title && shown.body == body)
            {
                center.removeDeliveredNotification(&item);
                remaining.swap_remove(at);

                if remaining.is_empty() {
                    break;
                }
            }
        }
    }

    pub(super) fn text(app: &AppHandle, title: &str, body: &str) -> NotificationResult<()> {
        sender(app);
        let icon = notification_icon(app);
        notification(title, body, icon.as_deref())
            .asynchronous(true)
            .send()
            .map(|_| ())
    }

    fn notification<'a>(title: &'a str, body: &'a str, icon: Option<&'a str>) -> Notification<'a> {
        let mut notification = Notification::new();
        notification.title(title).message(body);

        if let Some(icon) = icon {
            notification.app_icon(icon);
        }

        notification
    }

    /// Shows a notification and blocks until it is clicked, answered or
    /// cleared.
    fn deliver(
        app: &AppHandle,
        title: &str,
        body: &str,
        asks: bool,
    ) -> NotificationResult<NotificationResponse> {
        sender(app);
        let icon = notification_icon(app);
        let mut notification = notification(title, body, icon.as_deref());
        notification.wait_for_click(true);

        if asks {
            notification
                .main_button(MainButton::SingleAction(ALLOW))
                .close_button(DENY);
        }

        notification.send()
    }

    /// Notifications come from Thingy, as the notification plugin's do;
    /// from Terminal in development, where Thingy has no bundle.
    fn sender(app: &AppHandle) {
        static SET: Once = Once::new();
        SET.call_once(|| {
            let identifier = app.config().identifier.clone();
            let id = if tauri::is_dev() {
                "com.apple.Terminal"
            } else {
                identifier.as_str()
            };
            // The plugin may have set the same one first, which is fine.
            if let Err(e) = mac_notification_sys::set_application(id) {
                log::debug!("naming the app notifications come from: {e}");
            }
        });
    }
}

#[cfg(test)]
#[path = "../tests/notices_notify.rs"]
mod tests;
