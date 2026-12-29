//! Sharing a chat with another server: the requests of both users' apps.

use super::Reply;
use crate::{api::router::Cx, protocol::*};

pub(super) async fn preview_share(
    cx: Cx,
    PreviewShare { session_id }: PreviewShare,
) -> Reply<SharePreview> {
    let no_address = cx.app.no_share_address(&cx.user).await?;
    let shares = cx.app.shares();
    shares.preview(&cx.user, session_id, no_address).await
}

pub(super) async fn make_share(
    cx: Cx,
    MakeShare {
        session_id,
        person,
        digest,
    }: MakeShare,
) -> Reply<MadeShare> {
    let address = cx.app.share_address().await?;
    let shares = cx.app.shares();
    shares
        .make(&cx.user, session_id, person, &digest, address)
        .await
}

pub(super) async fn list_shares(cx: Cx, _: ListShares) -> Reply<Vec<MadeShare>> {
    cx.app.shares().list(&cx.user).await
}

pub(super) async fn cancel_share(cx: Cx, CancelShare { id }: CancelShare) -> Reply<()> {
    cx.app.shares().cancel(&cx.user, id).await
}

pub(super) async fn list_share_requests(cx: Cx, _: ListShareRequests) -> Reply<Vec<ShareRequest>> {
    cx.app.shares().requests(&cx.user).await
}

pub(super) async fn answer_share_request(
    cx: Cx,
    AnswerShareRequest {
        id,
        approve,
        save_as,
    }: AnswerShareRequest,
) -> Reply<()> {
    let shares = cx.app.shares();
    shares.answer_request(&cx.user, id, approve, save_as).await
}

pub(super) async fn list_share_people(cx: Cx, _: ListSharePeople) -> Reply<Vec<SharePerson>> {
    cx.app.shares().people(&cx.user).await
}

pub(super) async fn remove_share_person(
    cx: Cx,
    RemoveSharePerson { id }: RemoveSharePerson,
) -> Reply<()> {
    cx.app.shares().remove_person(&cx.user, id).await
}

pub(super) async fn open_share(cx: Cx, OpenShare { link }: OpenShare) -> Reply<IncomingShare> {
    cx.app.shares().open(&cx.user, link.expose()).await
}

pub(super) async fn list_incoming_shares(
    cx: Cx,
    ListIncomingShares { copy_of }: ListIncomingShares,
) -> Reply<Vec<IncomingShare>> {
    cx.app.shares().incoming(&cx.user, copy_of).await
}

pub(super) async fn answer_incoming_share(
    cx: Cx,
    AnswerIncomingShare { id, add }: AnswerIncomingShare,
) -> Reply<Option<Session>> {
    cx.app.shares().answer_incoming(&cx.user, id, add).await
}
