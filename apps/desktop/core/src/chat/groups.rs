//! Group chats as the bar draws them: a group, its messages and who wrote
//! each.

use crate::chat::markdown;
use serde::Serialize;
use thingy_proto::{Group, GroupAuthor, GroupChat, GroupMember, GroupMessage, ImageRef};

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
