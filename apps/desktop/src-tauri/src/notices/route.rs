//! What each notice the server pushes does to the tray, the windows and
//! live mode, and when it shows as a macOS notification.

use super::{alerts, notify, work};
use crate::{
    bar, center,
    thingy::{
        Notices, Thingy,
        state::{LinkState, NoticeVoice},
    },
    tray,
    voice::Voice,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use thingy_desktop_core::notices::{WaitingReason, is_alert, may_be_alert, waiting_reason};
use thingy_proto::Notice;

/// A chat waiting on the user, for the in-app notifications bell.
#[derive(Debug, Clone, Serialize)]
struct ChatWaiting {
    id: String,
    title: String,
    reason: WaitingReason,
}

/// Routes what the server pushes. It pushes notices to every key on the
/// account; the first one this key gets means the phone linked it.
pub(crate) async fn serve(
    app: AppHandle,
    thingy: Arc<Thingy>,
    voice: Arc<Voice>,
    mut notices: Notices,
) {
    while let Some(notice) = notices.recv().await {
        // Signed out, the server's notices are not heard.
        if thingy.signed_out() {
            continue;
        }

        if thingy.link_state() == LinkState::Unlinked {
            thingy.set_link_state(LinkState::Linked);
            tray::became_linked(&app);
        }

        route(&app, &thingy, &voice, notice);
    }
}

/// What `notice` does to the tray, the windows and live mode.
fn route(app: &AppHandle, thingy: &Arc<Thingy>, voice: &Arc<Voice>, notice: Notice) {
    // Checked before `changed`, which a resolved question also sets.
    if let Some(query_id) = notice.resolved_question() {
        notify::dismiss_session(app, &notice.session_id);
        let resolved = work::Resolved {
            session_id: notice.session_id.clone(),
            query_id: query_id.to_owned(),
        };
        let _ = app.emit("work-resolved", resolved);
        voice.withdrawn(query_id);
        return;
    }

    // Group chats were removed: a server that still has them is not heard.
    if notice.group {
        return;
    }

    // Shares are in no chat, and their notices do not say what they are about.
    if notice.session_id.is_empty() {
        let _ = app.emit("shares-changed", ());
    }

    if notice.changed {
        // The assistant started or ended an alert if the session is empty.
        if notice.session_id.is_empty() {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { alerts::refresh(&app).await });
        }

        let _ = app.emit("sessions-changed", notice.session_id);
        tauri::async_runtime::spawn(tray::refresh_recent(app.clone()));
        return;
    }

    // Background work asks only through a notice, so its chat keeps a
    // card for the question.
    if let Some(question) =
        work::WorkQuestion::from_notice(&notice.session_id, notice.approval.as_ref())
    {
        let _ = app.emit("work-question", question);
    }
    // A chat finished on its own may be an alert, which is a notification
    // and never a chat opening by itself: the server says. A question
    // waiting on an approval or input is a chat's, and goes straight to
    // its OS notification.
    if may_be_alert(&notice) {
        tauri::async_runtime::spawn(arrived(app.clone(), thingy.clone(), voice.clone(), notice));
        return;
    }

    chat_notice(app, thingy, voice, notice, false);
}

/// A chat notice that may be an alert. An alert shows as a macOS
/// notification, which opens it in the bell's pane, and as a row there;
/// nothing else opens by itself. Any other chat notice goes on as usual.
async fn arrived(app: AppHandle, thingy: Arc<Thingy>, voice: Arc<Voice>, notice: Notice) {
    let alerts = match thingy.alerts().await {
        Ok(alerts) => alerts,
        Err(e) => {
            log::info!("reading the alerts: {e}");
            None
        }
    };
    let is_alert = is_alert(alerts.as_deref(), &notice);

    if alerts.is_some()
        && let Err(e) = app.emit("alerts", alerts)
    {
        log::warn!("telling the windows about the alerts: {e}");
    }

    chat_notice(&app, &thingy, &voice, notice, is_alert);
}

/// A notice for a chat: nothing while it is on screen, else the macOS
/// notification, or the offer of a voice note. An `alert` opens in the
/// notifications pane when clicked.
fn chat_notice(app: &AppHandle, thingy: &Thingy, voice: &Arc<Voice>, notice: Notice, alert: bool) {
    if chat_on_screen(app, thingy, &notice.session_id) {
        return;
    }

    if let Some(reason) = waiting_reason(&notice) {
        let _ = app.emit(
            "chat-waiting",
            ChatWaiting {
                id: notice.session_id.clone(),
                title: notice.title.clone(),
                reason,
            },
        );
    }
    // While live mode is on in the orb, an approval asks there.
    let Some(notice) = voice.approval_notice(notice) else {
        return;
    };

    match voice.wants(&notice) {
        NoticeVoice::Aloud => {
            tauri::async_runtime::spawn(voice.clone().speak_notice(notice));
        }
        NoticeVoice::Ask => voice.offer(notice),
        NoticeVoice::Off if alert => notify::alert(app, &notice),
        NoticeVoice::Off => notify::notice(app, &notice),
    }
}

/// Whether the user has chat `session` in front of them, so it needs no notice.
pub(super) fn chat_on_screen(app: &AppHandle, thingy: &Thingy, session: &str) -> bool {
    center::on_screen(&seen(app, thingy.session(), focused_center(app)), session)
}

/// What the command center window with focus shows; nothing while it has none.
fn focused_center(app: &AppHandle) -> Option<String> {
    app.webview_windows()
        .into_iter()
        .find(|(label, w)| center::is_center(label) && w.is_focused().unwrap_or(false))
        .and_then(|(label, _)| app.state::<center::Shown>().get(&label))
}

/// What is on screen: the bar's chat while the bar is open, and `window`,
/// what the focused command center window shows.
fn seen(app: &AppHandle, bar: Option<String>, window: Option<String>) -> center::Seen {
    center::Seen {
        bar: bar.filter(|_| bar::is_open(app)),
        window,
    }
}
