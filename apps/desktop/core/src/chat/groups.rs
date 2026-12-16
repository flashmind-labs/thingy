//! Group chats as the bar draws them: a group, its messages and who wrote
//! each, invites and approvals; and opening, sending to, creating, joining
//! and leaving a group.

use crate::{
    chat::{history::Pictures, markdown},
    error::{DesktopError, Result},
    thingy::{DataImage, Field, Thingy, image_uris, qr_svg},
};
use serde::Serialize;
use thingy_proto::{
    ApiError, CreateGroup, GetGroup, GetGroupImages, Group, GroupAuthor, GroupChat, GroupInvite,
    GroupMember, GroupMessage, GroupPreview, ImageRef, JoinGroup, LeaveGroup, ListGroups,
    PeekGroup, PendingApproval, SendToGroup, format_group_code, group_code,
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

/// An invite as the bar shows it: the code to read out and its QR.
#[derive(Debug, Clone, Serialize)]
pub struct InviteView {
    pub code: String,
    pub url: String,
    pub qr_svg: String,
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

impl GroupApproval {
    /// What group `group_id` waits on in `pending`.
    pub fn new(group_id: String, pending: &PendingApproval) -> Self {
        Self {
            group_id,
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
        }
    }
}

/// The group a typed code or pasted link opens, before joining it.
#[derive(Debug, Serialize)]
pub struct Found {
    pub token: String,
    pub preview: GroupPreview,
}

/// The groups, from the local copy, or from the server before the copy
/// first caught up.
pub async fn list(thingy: &Thingy) -> Result<Vec<GroupView>> {
    if let Some(groups) = thingy.chats().groups() {
        return Ok(groups);
    }

    if !thingy.has_server() {
        return Ok(Vec::new());
    }

    let groups = thingy.call(ListGroups {}).await?;
    Ok(groups.into_iter().map(GroupView::from).collect())
}

/// Group `id` with its messages and their pictures, from the local copy
/// when it has it.
pub async fn open(thingy: &Thingy, id: &str) -> Result<GroupChatView> {
    if let Some(view) = Uuid::parse_str(id)
        .ok()
        .and_then(|g| thingy.chats().group(g))
    {
        return Ok(view);
    }

    let (chat, images) = join!(
        thingy.call(GetGroup { id: id.to_owned() }),
        thingy.call(GetGroupImages {
            group_id: id.to_owned()
        }),
    );
    let mut view = GroupChatView::from(chat?);
    let mut pictures = Pictures::new(images);

    for message in &mut view.messages {
        message.images = pictures.take(message.seq);
    }

    Ok(view)
}

/// Sends `message` with `images` to group `group_id`.
pub async fn send(
    thingy: &Thingy,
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

/// Starts group `name`, where this user goes by `member_name`.
pub async fn create(thingy: &Thingy, name: String, member_name: String) -> Result<GroupView> {
    let group = thingy
        .call(CreateGroup {
            id: Uuid::new_v4(),
            name,
            member_name,
        })
        .await?;
    Ok(group.into())
}

/// The invite to group `id`, a new one when `reset`.
pub async fn invite(thingy: &Thingy, id: String, reset: bool) -> Result<InviteView> {
    let link = thingy.call(GroupInvite { id, reset }).await?;
    Ok(InviteView {
        code: format_group_code(&link.token),
        qr_svg: qr_svg(&link.url)?,
        url: link.url,
    })
}

/// The group a typed code or pasted link opens.
pub async fn peek(thingy: &Thingy, code: &str) -> Result<Found> {
    let token = group_code(code).ok_or_else(|| DesktopError::BadRequest(NO_GROUP.into()))?;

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

/// Joins the group `token` opens, as `member_name`.
pub async fn join(thingy: &Thingy, token: String, member_name: String) -> Result<GroupView> {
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

/// Leaves group `id`, which the local copy and the bar forget.
pub async fn leave(thingy: &Thingy, id: &str) -> Result<()> {
    thingy.call(LeaveGroup { id: id.to_owned() }).await?;

    if let Ok(group) = Uuid::parse_str(id) {
        thingy.chats().forget(group);
    }

    if thingy.group().as_deref() == Some(id) {
        thingy.set_group(None);
    }

    Ok(())
}

/// Whether Thingy is writing in group `group_id`, which the local copy does
/// not know.
pub async fn typing(thingy: &Thingy, group_id: &str) -> Result<bool> {
    if !thingy.has_server() {
        return Ok(false);
    }

    let groups = thingy.call(ListGroups {}).await?;
    Ok(groups
        .into_iter()
        .any(|group| group.id == group_id && group.thingy_typing))
}
