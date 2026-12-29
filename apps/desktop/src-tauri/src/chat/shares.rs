//! Commands for sharing a chat with another person's Thingy: making and
//! cancelling a link, answering who asks for it, and taking a chat that
//! someone shares. A link is a secret, so none of this puts one in the log.

use crate::{
    center,
    error::{DesktopError, Result, known, unknown_op, worded},
    thingy::Service,
};
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State, Window};
use thingy_proto::{
    AnswerIncomingShare, AnswerShareRequest, ApiError, CancelShare, CopyDigest, IncomingShare,
    ListIncomingShares, ListSharePeople, ListShareRequests, ListShares, MadeShare, MakeShare,
    OpenShare, PreviewShare, RemoveSharePerson, SecretText, Session, SharePerson, SharePreview,
    ShareRequest,
};
use uuid::Uuid;

/// What starts a share link that opens the app.
pub(crate) const LINK: &str = "thingy://share#";

/// Another app can send any number of links. The window has the same limit.
const WAITING_LIMIT: usize = 20;

/// The share links the app was opened with, until the window takes them. They have
/// their own place, as a `CenterTarget` goes into notifications and events.
#[derive(Default)]
pub(crate) struct OpenedLinks(Mutex<Vec<SecretText>>);

impl OpenedLinks {
    /// Keeps each link once, the one that came last at the end.
    fn push(&self, link: SecretText) {
        let mut links = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        links.retain(|waits| *waits != link);
        links.push(link);

        let over = links.len().saturating_sub(WAITING_LIMIT);
        links.drain(..over);
    }

    fn take(&self) -> Vec<SecretText> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Takes a share link the system opened Thingy with. The window shows it and
/// asks the user before anything goes to the sender's server.
pub(crate) fn open_link(app: &AppHandle, link: SecretText) {
    app.state::<OpenedLinks>().push(link);

    if let Err(e) = center::open(app) {
        log::warn!("opening the window for a share link: {e}");
    }
    // A window still loading takes the link when it is ready, so a lost event
    // only goes to the log.
    if let Err(e) = app.emit_to(center::window::LABEL, "share-link", ()) {
        log::warn!("telling the window about a share link: {e}");
    }
}

/// The share links the app was opened with, oldest first, each once. Only the main window, the
/// one `open_link` shows, gets them.
#[tauri::command]
pub fn take_share_link(window: Window, opened: State<'_, OpenedLinks>) -> Vec<SecretText> {
    match window.label() {
        center::window::LABEL => opened.take(),
        _ => Vec::new(),
    }
}

/// What a request the user made answers, in words the window can show.
fn told<T>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(e) if unknown_op(&e) => Err(DesktopError::BadRequest(
            "Update your Thingy server to share chats.".into(),
        )),
        Err(DesktopError::Api(ApiError::Conflict { message })) => {
            Err(DesktopError::BadRequest(message))
        }
        answer => worded(answer),
    }
}

/// A list the window follows; empty from a server too old to share.
fn listed<T>(answer: Result<Vec<T>>) -> Result<Vec<T>> {
    Ok(known(answer)?.unwrap_or_default())
}

#[tauri::command]
pub async fn preview_share(thingy: Service<'_>, session: Uuid) -> Result<SharePreview> {
    let request = PreviewShare {
        session_id: session,
    };
    told(thingy.call(request).await)
}

#[tauri::command]
pub async fn make_share(
    thingy: Service<'_>,
    session: Uuid,
    person: Option<Uuid>,
    digest: CopyDigest,
) -> Result<MadeShare> {
    let request = MakeShare {
        session_id: session,
        person,
        digest,
    };
    told(thingy.call(request).await)
}

#[tauri::command]
pub async fn list_shares(thingy: Service<'_>) -> Result<Vec<MadeShare>> {
    listed(thingy.call(ListShares {}).await)
}

#[tauri::command]
pub async fn cancel_share(thingy: Service<'_>, id: Uuid) -> Result<()> {
    told(thingy.call(CancelShare { id }).await)
}

#[tauri::command]
pub async fn list_share_requests(thingy: Service<'_>) -> Result<Vec<ShareRequest>> {
    listed(thingy.call(ListShareRequests {}).await)
}

/// Approves or refuses request `id`. Approving with `save_as` saves the
/// person under that name.
#[tauri::command]
pub async fn answer_share_request(
    thingy: Service<'_>,
    id: Uuid,
    approve: bool,
    save_as: Option<String>,
) -> Result<()> {
    let request = AnswerShareRequest {
        id,
        approve,
        save_as,
    };
    told(thingy.call(request).await)
}

#[tauri::command]
pub async fn list_share_people(thingy: Service<'_>) -> Result<Vec<SharePerson>> {
    listed(thingy.call(ListSharePeople {}).await)
}

#[tauri::command]
pub async fn remove_share_person(thingy: Service<'_>, id: Uuid) -> Result<()> {
    told(thingy.call(RemoveSharePerson { id }).await)
}

/// Asks the sender's server for the chat of `link`, which tells that server
/// about this user's: the window asks first.
#[tauri::command]
pub async fn open_share(thingy: Service<'_>, link: SecretText) -> Result<IncomingShare> {
    told(thingy.call(OpenShare { link }).await)
}

/// The shares the user opened, with the text of the one `copy_of` names.
#[tauri::command]
pub async fn list_incoming_shares(
    thingy: Service<'_>,
    copy_of: Option<Uuid>,
) -> Result<Vec<IncomingShare>> {
    listed(thingy.call(ListIncomingShares { copy_of }).await)
}

/// Adds the copy of share `id` and answers with its chat, or discards it.
#[tauri::command]
pub async fn answer_incoming_share(
    thingy: Service<'_>,
    id: Uuid,
    add: bool,
) -> Result<Option<Session>> {
    told(thingy.call(AnswerIncomingShare { id, add }).await)
}

#[cfg(test)]
#[path = "../tests/chat_shares.rs"]
mod tests;
