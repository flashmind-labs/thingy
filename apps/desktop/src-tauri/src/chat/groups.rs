//! Group chats: how the bar draws them, and its commands to open, send to,
//! create, join, leave and invite to a group.

use crate::{
    center::{self, Chat, Shown},
    chat::{history::Pictures, markdown},
    error::{DesktopError, Result},
    thingy::{DataImage, Field, Service, image_uris, qr_svg},
};
use serde::Serialize;
use tauri::{State, WebviewWindow};
use thingy_proto::{
    AnswerGroupApproval, ApiError, CreateGroup, DeleteGroupReminder, GetGroup, GetGroupImages,
    Group, GroupAuthor, GroupChat, GroupInvite, GroupMember, GroupMessage, GroupPreview,
    GroupReminder, ImageRef, JoinGroup, LeaveGroup, ListGroupReminders, ListGroups, PeekGroup,
    PinGroup, SendToGroup, ShareGroupApps, format_group_code, group_code,
};
use tokio::join;
use uuid::Uuid;

/// What the bar shows for a code that finds no group.
const NO_GROUP: &str = "No group has this code. Check it, or ask for a new one.";

#[derive(Debug, Clone, Serialize)]
pub struct GroupView {
    pub id: String,
    pub name: String,
    pub members: Vec<GroupMember>,
    pub last: Option<MessageView>,
    pub updated_at: i64,
    pub thingy_typing: bool,
    pub pinned: bool,
    pub apps_shared: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    Member { name: String, you: bool },
    Thingy,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageView {
    pub seq: i64,
    pub author: Author,
    /// As written. People's messages show as plain text.
    pub text: String,
    /// Thingy's replies as sanitized HTML, empty for people's.
    pub html: String,
    pub timestamp: i64,
    /// The pictures sent with it, filled in from `GetGroupImages`.
    pub images: Vec<ImageRef>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupChatView {
    pub group: GroupView,
    pub messages: Vec<MessageView>,
}

/// An invite as the bar shows it: the code to read out and its QR.
#[derive(Debug, Clone, Serialize)]
pub struct InviteView {
    pub code: String,
    pub url: String,
    pub qr_svg: String,
}

impl From<GroupMessage> for MessageView {
    fn from(m: GroupMessage) -> Self {
        let (author, html) = match m.author {
            GroupAuthor::Member { name, you } => (Author::Member { name, you }, String::new()),
            GroupAuthor::Thingy {} => (Author::Thingy, markdown::to_html(&m.content)),
        };
        Self {
            seq: m.seq,
            author,
            text: m.content,
            html,
            timestamp: m.timestamp,
            images: Vec::new(),
        }
    }
}

impl From<Group> for GroupView {
    fn from(g: Group) -> Self {
        Self {
            id: g.id,
            name: g.name,
            members: g.members,
            last: g.last.map(MessageView::from),
            updated_at: g.updated_at,
            thingy_typing: g.thingy_typing,
            pinned: g.pinned,
            apps_shared: g.apps_shared,
        }
    }
}

impl From<GroupChat> for GroupChatView {
    fn from(c: GroupChat) -> Self {
        Self {
            group: c.group.into(),
            messages: c.messages.into_iter().map(MessageView::from).collect(),
        }
    }
}

/// A tool call in a group waiting for this user's OK, which the bar shows
/// on the group.
#[derive(Debug, Clone, Serialize)]
pub struct GroupApproval {
    pub group_id: String,
    pub query_id: String,
    pub app: String,
    pub action: String,
    pub fields: Vec<Field>,
}

#[tauri::command]
pub async fn list_groups(thingy: Service<'_>) -> Result<Vec<GroupView>> {
    // The copy answers at once; the server only before it first caught up.
    if let Some(groups) = thingy.chats().groups() {
        return Ok(groups);
    }

    if !thingy.has_server() {
        return Ok(Vec::new());
    }

    let groups = thingy.call(ListGroups {}).await?;
    Ok(groups.into_iter().map(GroupView::from).collect())
}

#[tauri::command]
pub async fn open_group(
    window: WebviewWindow,
    thingy: Service<'_>,
    id: String,
) -> Result<GroupChatView> {
    // Made current before loading, so closing the group meanwhile is not undone.
    center::remember_for(&window, &thingy, Chat::Group(Some(id.clone())));

    if let Some(view) = Uuid::parse_str(&id)
        .ok()
        .and_then(|g| thingy.chats().group(g))
    {
        return Ok(view);
    }

    let (chat, images) = join!(
        thingy.call(GetGroup { id: id.clone() }),
        thingy.call(GetGroupImages {
            group_id: id.clone()
        }),
    );
    let mut view = GroupChatView::from(chat?);
    let mut pictures = Pictures::new(images);

    for message in &mut view.messages {
        message.images = pictures.take(message.seq);
    }

    Ok(view)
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
    let images = image_uris(images)?;
    let sent = thingy
        .call(SendToGroup {
            group_id,
            request_id: Uuid::new_v4(),
            message,
            images,
        })
        .await?;
    Ok(sent.into())
}

#[tauri::command]
pub async fn create_group(
    thingy: Service<'_>,
    name: String,
    member_name: String,
) -> Result<GroupView> {
    let group = thingy
        .call(CreateGroup {
            id: Uuid::new_v4(),
            name,
            member_name,
        })
        .await?;
    Ok(group.into())
}

#[tauri::command]
pub async fn group_invite(thingy: Service<'_>, id: String, reset: bool) -> Result<InviteView> {
    let link = thingy.call(GroupInvite { id, reset }).await?;
    Ok(InviteView {
        code: format_group_code(&link.token),
        qr_svg: qr_svg(&link.url)?,
        url: link.url,
    })
}

/// The group a typed code or pasted link opens, before joining it.
#[derive(Serialize)]
pub struct Found {
    token: String,
    preview: GroupPreview,
}

#[tauri::command]
pub async fn peek_group(thingy: Service<'_>, code: String) -> Result<Found> {
    let token = group_code(&code).ok_or_else(|| DesktopError::BadRequest(NO_GROUP.into()))?;

    match thingy
        .call(PeekGroup {
            token: token.clone(),
        })
        .await
    {
        Ok(preview) => Ok(Found { token, preview }),
        Err(DesktopError::Api(ApiError::NotFound {})) => {
            Err(DesktopError::BadRequest(NO_GROUP.into()))
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn join_group(
    thingy: Service<'_>,
    token: String,
    member_name: String,
) -> Result<GroupView> {
    let name = member_name.clone();

    match thingy.call(JoinGroup { token, member_name }).await {
        Ok(group) => Ok(group.into()),
        Err(DesktopError::Api(ApiError::Conflict { .. })) => Err(DesktopError::BadRequest(
            format!("Someone in the group already goes by {name}"),
        )),
        Err(DesktopError::Api(ApiError::NotFound {})) => Err(DesktopError::BadRequest(
            "This code no longer works. Ask for a new one.".into(),
        )),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn leave_group(thingy: Service<'_>, shown: State<'_, Shown>, id: String) -> Result<()> {
    thingy.call(LeaveGroup { id: id.clone() }).await?;

    if let Ok(group) = Uuid::parse_str(&id) {
        thingy.chats().forget(group);
    }

    if thingy.group().as_deref() == Some(id.as_str()) {
        thingy.set_group(None);
    }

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
    if !thingy.has_server() {
        return Ok(false);
    }

    let groups = thingy.call(ListGroups {}).await?;
    Ok(groups
        .into_iter()
        .any(|group| group.id == group_id && group.thingy_typing))
}
