//! macOS notifications, through GPUI's notification center: a click opens
//! what one is about, and one that asks for approval has Allow and Deny
//! (`notices/notify.rs` in the Tauri app). Only a bundled app can post
//! them; elsewhere they go to the log.

use super::open;
use crate::link::Link;
use gpui_kit::{
    App, Global, SharedString, SystemNotification, SystemNotificationAction,
    SystemNotificationResponse,
};
use std::collections::HashMap;
use thingy_desktop_core::{
    approvals::Decision,
    center::CenterTarget,
    error::{DesktopError, Result},
    notices::{Ask, ask, click_target, work},
};
use thingy_proto::{AnswerGroupApproval, ApiError, Notice};

/// The buttons on a notification that asks.
const ALLOW: &str = "allow";
const DENY: &str = "deny";

/// What the notifications on screen open and answer, by tag.
#[derive(Default)]
struct Shown {
    next: u64,
    notices: HashMap<SharedString, Waiting>,
}

impl Global for Shown {}

/// A notification that opens `target` and may answer `ask`.
struct Waiting {
    target: CenterTarget,
    ask: Option<Ask>,
}

/// What a press on a notification did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reply {
    Open,
    Answer(bool),
    Nothing,
}

pub(super) fn init(cx: &mut App) {
    cx.set_global(Shown::default());
    cx.on_system_notification_response(respond);
}

/// A notification with nothing to answer or open.
pub(super) fn text(cx: &mut App, title: &str, body: &str) {
    log::info!("notification: {title}");
    let tag = next_tag(cx);
    cx.show_system_notification(SystemNotification {
        tag,
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    });
}

/// Shows `notice`, which opens its chat or group when clicked and, when it
/// asks for approval, answers it from Allow or Deny.
#[expect(
    dead_code,
    reason = "the notices router calls it once this app takes the notices over from the Tauri app"
)]
pub(super) fn notice(cx: &mut App, notice: &Notice) {
    let notification = notification(next_tag(cx), notice);
    let waiting = Waiting {
        target: click_target(notice),
        ask: ask(notice),
    };
    cx.global_mut::<Shown>()
        .notices
        .insert(notification.tag.clone(), waiting);
    cx.show_system_notification(notification);
}

/// The notification for `notice`, with Allow and Deny when it asks.
pub(super) fn notification(tag: SharedString, notice: &Notice) -> SystemNotification {
    let actions = match ask(notice) {
        Some(_) => vec![
            SystemNotificationAction {
                id: ALLOW.into(),
                label: "Allow".into(),
            },
            SystemNotificationAction {
                id: DENY.into(),
                label: "Deny".into(),
            },
        ],
        None => Vec::new(),
    };

    SystemNotification {
        tag,
        title: notice.title.clone().into(),
        body: notice.body.clone().into(),
        actions,
    }
}

/// What pressing `action_id`, or the body when None, means.
pub(super) fn reply(action_id: Option<&str>) -> Reply {
    match action_id {
        None => Reply::Open,
        Some(ALLOW) => Reply::Answer(true),
        Some(DENY) => Reply::Answer(false),
        Some(_) => Reply::Nothing,
    }
}

fn next_tag(cx: &mut App) -> SharedString {
    let shown = cx.global_mut::<Shown>();
    shown.next += 1;
    format!("thingy-{}", shown.next).into()
}

fn respond(response: SystemNotificationResponse, cx: &mut App) {
    let Some(waiting) = cx.global_mut::<Shown>().notices.remove(&response.tag) else {
        // A plain one: a click brings up the window.
        if response.action_id.is_none() {
            open::show(cx, None);
        }

        return;
    };

    match (reply(response.action_id.as_deref()), waiting.ask) {
        (Reply::Open, _) => open::show(cx, Some(waiting.target)),
        (Reply::Answer(allow), Some(ask)) => answer(cx, ask, allow),
        _ => {}
    }
}

/// Answers `ask` from a notification's button. A failure shows as another
/// notification, since nothing else is on screen; one already answered
/// elsewhere only goes to the log.
fn answer(cx: &mut App, ask: Ask, allow: bool) {
    let answered = Link::global(cx).run(move |thingy| async move {
        match send_answer(&thingy, ask, allow).await {
            Err(DesktopError::Api(ApiError::Conflict { .. } | ApiError::NotFound {})) => {
                log::info!("a notification answered a question that no longer waits");
                Ok(())
            }
            done => done,
        }
    });
    cx.spawn(async move |cx| {
        if let Err(e) = answered.await {
            cx.update(|cx| text(cx, "Thingy could not send your answer", &e.to_string()));
        }
    })
    .detach();
}

async fn send_answer(
    thingy: &thingy_desktop_core::thingy::Thingy,
    ask: Ask,
    allow: bool,
) -> Result<()> {
    let decision = if allow {
        Decision::Allow
    } else {
        Decision::Deny
    };

    match ask {
        Ask::Turn { session, query_id } => thingy
            .approve(&session, query_id, decision)
            .await
            .map(|_| ()),
        // A withdrawn question is fine too: the work stopped or someone
        // answered it.
        Ask::Work { session, query_id } => work::answer(thingy, &session, query_id, decision)
            .await
            .map(|_| ()),
        Ask::Group { query_id, .. } => thingy
            .call(AnswerGroupApproval { query_id, allow })
            .await
            .map(|_| ()),
    }
}
