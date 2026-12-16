//! Group chats: the bar's commands to open, send to, create, join, leave
//! and invite to a group, over the core's (`thingy_desktop_core::chat::groups`).

pub use thingy_desktop_core::chat::groups::{
    Found, GroupApproval, GroupChatView, GroupView, InviteView, MessageView,
};

use crate::{
    center::{self, Chat, Shown},
    error::Result,
    thingy::{DataImage, Service},
};
use tauri::{State, WebviewWindow};
use thingy_desktop_core::chat::groups;
use thingy_proto::{
    AnswerGroupApproval, DeleteGroupReminder, GroupReminder, ListGroupReminders, PinGroup,
    ShareGroupApps,
};

#[tauri::command]
pub async fn list_groups(thingy: Service<'_>) -> Result<Vec<GroupView>> {
    // The copy answers at once; the server only before it first caught up.
    groups::list(&thingy).await
}

#[tauri::command]
pub async fn open_group(
    window: WebviewWindow,
    thingy: Service<'_>,
    id: String,
) -> Result<GroupChatView> {
    // Made current before loading, so closing the group meanwhile is not undone.
    center::remember_for(&window, &thingy, Chat::Group(Some(id.clone())));
    groups::open(&thingy, &id).await
}

/// The webview left the group, so its messages notify again.
#[tauri::command]
pub fn close_group(window: WebviewWindow, thingy: Service<'_>) {
    center::remember_for(&window, &thingy, Chat::Group(None));
}

#[tauri::command]
pub async fn send_to_group(
    thingy: Service<'_>,
    group_id: String,
    message: String,
    images: Vec<DataImage>,
) -> Result<MessageView> {
    groups::send(&thingy, group_id, message, images).await
}

#[tauri::command]
pub async fn create_group(
    thingy: Service<'_>,
    name: String,
    member_name: String,
) -> Result<GroupView> {
    groups::create(&thingy, name, member_name).await
}

#[tauri::command]
pub async fn group_invite(thingy: Service<'_>, id: String, reset: bool) -> Result<InviteView> {
    groups::invite(&thingy, id, reset).await
}

#[tauri::command]
pub async fn peek_group(thingy: Service<'_>, code: String) -> Result<Found> {
    groups::peek(&thingy, &code).await
}

#[tauri::command]
pub async fn join_group(
    thingy: Service<'_>,
    token: String,
    member_name: String,
) -> Result<GroupView> {
    groups::join(&thingy, token, member_name).await
}

#[tauri::command]
pub async fn leave_group(thingy: Service<'_>, shown: State<'_, Shown>, id: String) -> Result<()> {
    groups::leave(&thingy, &id).await?;
    shown.leave_group(&id);
    Ok(())
}

#[tauri::command]
pub async fn pin_group(thingy: Service<'_>, id: String, pinned: bool) -> Result<()> {
    thingy.call(PinGroup { id, pinned }).await
}

#[tauri::command]
pub async fn share_group_apps(thingy: Service<'_>, id: String, shared: bool) -> Result<()> {
    thingy.call(ShareGroupApps { id, shared }).await
}

#[tauri::command]
pub async fn list_group_reminders(
    thingy: Service<'_>,
    group_id: String,
) -> Result<Vec<GroupReminder>> {
    thingy.call(ListGroupReminders { group_id }).await
}

#[tauri::command]
pub async fn delete_group_reminder(
    thingy: Service<'_>,
    group_id: String,
    id: String,
) -> Result<()> {
    thingy.call(DeleteGroupReminder { group_id, id }).await
}

#[tauri::command]
pub async fn answer_group_approval(
    thingy: Service<'_>,
    query_id: String,
    allow: bool,
) -> Result<()> {
    thingy.call(AnswerGroupApproval { query_id, allow }).await
}

/// Whether Thingy is writing in group `group_id`, which the local copy does
/// not know. The bar asks while it waits for Thingy, instead of reloading
/// the whole group.
#[tauri::command]
pub async fn group_typing(thingy: Service<'_>, group_id: String) -> Result<bool> {
    groups::typing(&thingy, &group_id).await
}
