//! What each notice the server pushes does to the tray, the windows and
//! live mode, and when it shows as a macOS notification.

use super::{alerts, notify, work};
use crate::{
    bar, center,
    chat::groups::GroupApproval,
    thingy::{
        Field, Notices, Thingy,
        state::{LinkState, NoticeVoice},
    },
    tray,
    voice::Voice,
};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use thingy_proto::Notice;
use uuid::Uuid;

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
        let resolved = work::Resolved {
            session_id: notice.session_id.clone(),
            query_id: query_id.to_owned(),
        };
        let _ = app.emit("work-resolved", resolved);
        voice.withdrawn(query_id);
        return;
    }

    if notice.group {
        group_notice(app, thingy, notice);
        return;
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
    // waiting on an approval is a chat's, and goes to every device as ever.
    if notice.approval.is_none() && Uuid::parse_str(&notice.session_id).is_ok() {
        tauri::async_runtime::spawn(alerts::arrived(
            app.clone(),
            thingy.clone(),
            voice.clone(),
            notice,
        ));
        return;
    }

    chat_notice(app, thingy, voice, notice, false);
}

/// A notice for a chat: nothing while it is on screen, else the macOS
/// notification, or the offer of a voice note. An `alert` opens in the
/// notifications pane when clicked.
pub(super) fn chat_notice(
    app: &AppHandle,
    thingy: &Thingy,
    voice: &Arc<Voice>,
    notice: Notice,
    alert: bool,
) {
    let showing = focused_center(app);
    if center::on_screen(
        &seen(app, thingy.session(), showing.session),
        &notice.session_id,
    ) {
        return;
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

/// A message or change in a group. The bar refreshes it, and a message
/// notifies unless the bar shows that group.
fn group_notice(app: &AppHandle, thingy: &Thingy, notice: Notice) {
    let id = notice.session_id.clone();
    let _ = app.emit("group-changed", &id);

    if let Some(pending) = &notice.approval {
        let _ = app.emit(
            "group-approval",
            GroupApproval {
                group_id: id.clone(),
                query_id: pending.query_id.clone(),
                app: pending.approval.app.clone(),
                action: pending.approval.action.clone(),
                fields: pending
                    .approval
                    .fields
                    .iter()
                    .cloned()
                    .map(Field::from)
                    .collect(),
            },
        );
    }

    if notice.changed || notice.title.is_empty() {
        return;
    }
    // An approval still notifies: the bar may be on another chat by then.
    let showing = focused_center(app);

    if center::on_screen(&seen(app, thingy.group(), showing.group), &id)
        && notice.approval.is_none()
    {
        return;
    }

    notify::notice(app, &notice);
}

/// What the command center window with focus shows; nothing while it has none.
fn focused_center(app: &AppHandle) -> center::Showing {
    app.webview_windows()
        .into_iter()
        .find(|(label, w)| center::is_center(label) && w.is_focused().unwrap_or(false))
        .map(|(label, _)| app.state::<center::Shown>().get(&label))
        .unwrap_or_default()
}

/// What is on screen: the bar's chat while the bar is open, and `window`,
/// what the focused command center window shows.
fn seen(app: &AppHandle, bar: Option<String>, window: Option<String>) -> center::Seen {
    center::Seen {
        bar: bar.filter(|_| bar::is_open(app)),
        window,
    }
}
